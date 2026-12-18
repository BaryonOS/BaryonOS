#!/usr/bin/env python3
"""Recheck complete native M6c evidence before an atomic text-only archive."""
from __future__ import annotations
from pathlib import Path
import argparse
import json
import re
import shutil
import sys
import tempfile
from common import ROOT, BUILD, environment, save_json, sha256, sha256_bytes, source_hash
from capture_m6 import inside_run, read_json, raw_checks
from capture_gate import _replace_archive
from evidence_paths import capture_source, report as scrub_report, scrub_tree
from m6c_disk import Volume, synthetic_initial, verify_volume
from run_m6c import BOOT, CUTS, FAILURES, WINDOWS_CRASH_EXIT, normal_success, unique_markers, outcome_valid
from build import M6C_FAULT_CASES
from m6_observer import OBSERVER_CASES
from run import is_success
from test_m6c import test_sources


# These are the fixed outputs of run_m6c.py and an ordinary run.py M1 run.
# A claimed digest map is not allowed to decide which evidence is mandatory.
M6C_ARTIFACTS = frozenset((
    'esp/EFI/BOOT/BOOTX64.EFI', 'esp/kernel.elf', 'OVMF_CODE.fd',
    'OVMF_VARS.template.fd', 'OVMF_VARS.fd', 'test-disk.before.img',
    'test-disk.after.img', 'build-manifest.json', 'volume-manifest.json',
))
M1_ARTIFACTS = frozenset((
    'esp/EFI/BOOT/BOOTX64.EFI', 'esp/kernel.elf', 'OVMF_CODE.fd',
    'OVMF_VARS.template.fd',
))
HOST_GROUPS = {
    'strict-development-inventory': ('m6c-preflight', 'python',
        ('-B', 'tools/preflight.py', '--strict')),
    'catalog-core-and-wire-host-tests': ('m6c-host-tests', 'cargo',
        ('+1.100.0', 'test', '--locked', '--offline', '-p', 'catalog-core')),
    'external-oracle-and-crash-harness-tests': ('m6c-harness-tests', 'python',
        ('-B', '-m', 'unittest', 'discover', '-s', 'tests', '-p', 'test_m6c_*.py')),
}


def require_artifacts(report, phase):
    expected = {'m1': M1_ARTIFACTS, 'm6c': M6C_ARTIFACTS}[phase]
    actual = report.get('artifact_sha256')
    if not isinstance(actual, dict) or set(actual) != expected:
        raise ValueError(f'Incomplete or unexpected {phase} artifact set')


def check_host_group(name, evidence, expected_hashes, seen=None):
    """Bind each host requirement to its own log trio and exact executed argv."""
    if name not in HOST_GROUPS:
        raise ValueError('Unknown M6c host-test group')
    stem, program, arguments = HOST_GROUPS[name]
    logs = (BUILD/'logs').resolve(strict=True)
    logs.relative_to(BUILD.resolve(strict=True))
    evidence = Path(evidence)
    if not evidence.is_absolute():
        evidence = ROOT/evidence
    if (evidence.parent.resolve(strict=True) != logs
            or evidence.name != stem+'.stdout.txt'):
        raise ValueError('Host group requires its fixed exact log path')
    files = tuple(logs/(stem+suffix) for suffix in ('.stdout.txt', '.json', '.stderr.txt'))
    identities = set()
    for path in files:
        if path.is_symlink() or not path.is_file():
            raise ValueError('Host logs must be separate regular files')
        info = path.stat()
        identity = {('inode', info.st_dev, info.st_ino), ('path', str(path))}
        if identities.intersection(identity) or seen is not None and seen.intersection(identity):
            raise ValueError('Host groups cannot reuse the same physical log file')
        identities.update(identity)
    if (not isinstance(expected_hashes, dict)
            or set(expected_hashes) != {path.name for path in files}
            or any(not isinstance(value, str) or not re.fullmatch(r'[0-9a-f]{64}', value)
                   for value in expected_hashes.values())):
        raise ValueError('Host logs require exact gate-time SHA-256 hashes')
    if expected_hashes != {path.name: sha256(path) for path in files}:
        raise ValueError('Host logs changed after the gate')
    command = [sys.executable if program == 'python' else program, *arguments]
    command[0] = shutil.which(command[0], path=environment()['PATH']) or command[0]
    metadata = read_json(files[1], BUILD)
    if (not isinstance(metadata, dict)
            or metadata.get('command') != command or metadata.get('cwd') != str(ROOT)
            or type(metadata.get('returncode')) is not int or metadata['returncode'] != 0
            or metadata.get('timed_out', False) is not False):
        raise ValueError('Host command/working-directory/exit contract mismatch')
    if seen is not None:
        seen.update(identities)
    return files


def check_m1_run(directory, report, frozen):
    require_artifacts(report, 'm1')
    raw_checks(directory, report, frozen, BUILD)
    if (not is_success(report['raw_qemu_exit'], report['stdout'], report['timed_out'])
            or 'M6C:' in report['stdout'] or 'volume_path' in report):
        raise ValueError('Final M1 must be an ordinary M1 run')


def required_groups():
    groups=[(name,None,None) for name in ('strict-development-inventory',
        'catalog-core-and-wire-host-tests','external-oracle-and-crash-harness-tests')]
    for suffix in ('a','b'):
        name='normal-'+suffix
        groups += [(name,'normal',None),(name+'-cold-recovery','recover',name)]
    groups += [('same-binary-two-canary-images',None,None)]
    for case in ('errors','full','corrupt','legacy','vm-cut-before-rename','vm-cut-after-rename') + M6C_FAULT_CASES + tuple(OBSERVER_CASES):
        groups += [(case,case,None)]
        if case not in ('corrupt','legacy',*OBSERVER_CASES): groups += [(case+'-cold-recovery','recover',case)]
    return groups+[('m1-regression-after-m6c','m1',None)]


def check_run(directory,report,frozen):
    require_artifacts(report, 'm6c')
    raw_checks(directory,report,frozen, BUILD)
    case=report['case']
    image=inside_run(report['volume_path'], BUILD)
    metadata=read_json(directory/'volume-manifest.json', BUILD)
    if metadata!=read_json(image.parent/'volume.json', BUILD):
        raise ValueError('Volume manifest changed after run')
    volume=Volume(image.parent,metadata['seed'],synthetic_initial(metadata['seed'],metadata['variant']),
                  metadata['variant'],metadata['identity'])
    if volume.guard()!=image or volume.variant!=(case if case in ('corrupt','legacy') else 'normal'):
        raise ValueError('Volume identity/variant mismatch')
    before=(directory/'test-disk.before.img').read_bytes()
    after=(directory/'test-disk.after.img').read_bytes()
    if image.read_bytes()!=after:
        raise ValueError('Actual image changed after run')
    oracle=verify_volume(volume,report['stdout'],case=case,before=before)
    if not oracle['passed'] or oracle!=report['disk_oracle']:
        raise ValueError('Independent external disk oracle failed')
    manifest=read_json(directory/'build-manifest.json', BUILD)
    feature='milestone-m6c' if case=='normal' else 'test-m6c-'+case
    if (manifest.get('kernel_feature')!=feature or manifest.get('loader_feature') is not None
            or manifest['source_sha256']!=frozen
            or manifest['kernel']['sha256']!=report['artifact_sha256']['esp/kernel.elf']
            or manifest['loader']['sha256']!=report['artifact_sha256']['esp/EFI/BOOT/BOOTX64.EFI']
            or report.get('execution_error') or report.get('oracle_error')
            or report.get('observed_source_sha256')!=frozen):
        raise ValueError('Wrong feature/source/artifact or failed execution')
    if not outcome_valid(report['stdout'], case):
        raise ValueError('Unexpected or incomplete Unknown/no-replay evidence')
    if case in CUTS:
        point=CUTS[case]; crash=report['host_crash']; raw=report['raw_qemu_exit']
        if (report['timed_out'] or raw not in (-9,WINDOWS_CRASH_EXIT)
                or not crash['kill_requested'] or not crash['was_running_before_kill']
                or crash['real_process_returncode']!=raw or crash['termination_code_expected']!=raw
                or crash['requested_cut']!=point or crash['cut_lines']!=[f'M6C:CUT:{point}']
                or crash['required_live_hold_s']!=0.05
                or not unique_markers(report['stdout'],BOOT+('M6C:READY',f'M6C:CUT:{point}'))
                or not is_success(raw,report['stdout'],expected_exit=raw,
                    required_markers=BOOT+('M6C:READY',f'M6C:CUT:{point}'),forbidden_markers=FAILURES+('M6C:PASS','M1:PASS'))):
            raise ValueError('Not an actual external live-child termination')
    elif not normal_success(report['raw_qemu_exit'],report['stdout'],report['timed_out'],case):
        raise ValueError('Raw normal guest evidence failed')
    if case=='recover':
        previous=inside_run(report['previous_stage'], BUILD); old=read_json(previous/'result.json', BUILD)
        if (previous==directory or old.get('case') in ('recover','corrupt','legacy') or old.get('passed') is not True
                or old['source_sha256']!=frozen or old['volume_path']!=report['volume_path']
                or old['disk_oracle']['identity']!=volume.identity
                or (previous/'test-disk.after.img').read_bytes()!=before or before!=after):
            raise ValueError('Recovery is not the exact previous image in a separate invocation')
    elif before!=volume.initial:
        raise ValueError('Mutator did not start with its fresh synthetic fixture')


def archive_destination(destination=None):
    root = (ROOT/'docs/verification').resolve()
    target = (ROOT/(destination or 'docs/verification/m6d')).resolve()
    # Atomic replacement owns one archive directory only. Accepting the root
    # itself would replace all historical evidence rather than a single run.
    if target.parent != root or target == root:
        raise ValueError('Destination must be one direct child of docs/verification')
    return target


def capture(destination=None):
    destination = archive_destination(destination)
    suite=read_json(BUILD/'m6c-test-results.json', BUILD); frozen=source_hash()
    if (suite.get('status')!='completed' or suite.get('passed') is not True
            or suite.get('source_sha256')!=frozen or suite.get('host_test_sha256')!=test_sources()):
        raise ValueError('Only a complete passed gate on unchanged source/tests can be captured')
    expected=required_groups(); groups=suite['results']
    if [g['name'] for g in groups]!=[name for name,_,_ in expected]:
        raise ValueError('Missing/reordered/duplicate M6c coverage')
    runs=[]; by_name={}; host_files=[]; host_seen=set(); host_hashes={}
    for group,(name,case,parent) in zip(groups,expected):
        if group.get('passed') is not True: raise ValueError('Failed group cannot be relabeled')
        evidence=Path(group['evidence'])
        if not evidence.is_absolute(): evidence=ROOT/evidence
        if case is not None:
            directory=inside_run(evidence, BUILD); report=read_json(directory/'result.json', BUILD)
            if case=='m1':
                check_m1_run(directory,report,frozen)
            else:
                if report.get('case')!=case: raise ValueError('Group executed a different case')
                check_run(directory,report,frozen)
                if parent and report['previous_stage']!=by_name[parent]['run_directory']:
                    raise ValueError('Recovery is attached to a different parent')
            by_name[name]=report; runs.append(report)
        else:
            if name=='same-binary-two-canary-images':
                if evidence != BUILD/'logs/m6c-two-image-check.json':
                    raise ValueError('Two-image check requires its fixed log path')
                raw = capture_source(evidence, BUILD).read_bytes()
                hashes = {evidence.name: sha256_bytes(raw)}
                if group.get('log_sha256') != hashes:
                    raise ValueError('Two-image check requires the exact gate-time digest')
                saved = json.loads(raw.decode('utf-8'))
                a,b=by_name['normal-a'],by_name['normal-b']
                if saved.get('run_directories') != [a['run_directory'], b['run_directory']]:
                    raise ValueError('Two-image check refers to different runs')
                checks=dict(same_kernel=a['artifact_sha256']['esp/kernel.elf']==b['artifact_sha256']['esp/kernel.elf'],
                    same_loader=a['artifact_sha256']['esp/EFI/BOOT/BOOTX64.EFI']==b['artifact_sha256']['esp/EFI/BOOT/BOOTX64.EFI'],
                    different_canary_images=a['disk_oracle']['sha256_initial']!=b['disk_oracle']['sha256_initial'],
                    same_explicit_fixture_state=a['disk_oracle']['state']==b['disk_oracle']['state'])
                if not all(checks.values()) or saved['checks']!=checks or saved['passed'] is not True:
                    raise ValueError('Two-image check does not match actual runs')
                host_files.append(evidence)
                host_hashes.update(hashes)
            else:
                expected_hashes=group.get('log_sha256')
                host_files.extend(check_host_group(name,evidence,expected_hashes,host_seen))
                host_hashes.update(expected_hashes)
    required_runs = 15 + 2 * len(M6C_FAULT_CASES) + len(OBSERVER_CASES)
    if len(runs)!=required_runs or len({r['run_directory'] for r in runs})!=required_runs:
        raise ValueError(f'Gate requires {required_runs} distinct real VM invocations')
    destination.parent.mkdir(parents=True,exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='m6c-capture-',dir=BUILD) as temporary:
        staged=Path(temporary)/'archive'; staged.mkdir()
        for path in host_files: shutil.copy2(path,staged/path.name)
        for name, expected_hash in host_hashes.items():
            if sha256(staged/name)!=expected_hash:
                raise ValueError('Host logs changed while archiving')
        save_json(staged/'suite.json',suite)
        save_json(staged/'guest-runs.json',runs)
        save_json(staged/'capture.json',dict(passed=True,source_sha256=frozen,groups=len(groups),
            vm_invocations=len(runs),scope='Raw output, exit, image, hash, exact coverage and recovery links rechecked.',
            files={p.name:sha256(p) for p in staged.iterdir() if p.is_file()}))
        # Publish without host paths (#713); the raw run directories stay local.
        print(scrub_report(scrub_tree(staged)))
        _replace_archive(staged,destination)
    print(f'M6c capture passed: {len(groups)} groups, {len(runs)} distinct actual VM runs')


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--destination',default='docs/verification/m6d')
    capture(parser.parse_args().destination)
