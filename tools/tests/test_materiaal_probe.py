"""Host counterexamples for the evidence runner, never guest execution proof."""
from contextlib import ExitStack
import copy
import hashlib
import os
from pathlib import Path
import shutil
import sys
import tempfile
import unittest
from unittest.mock import Mock, patch

sys.path.insert(0,str(Path(__file__).resolve().parents[1]))
import run_materiaal_probe as d
import run_fpu as f
from test_display_probe import user_elf


ACPI_DIAGNOSTICS = ("ACPI:UNAVAILABLE:NO_DMAR", "DEVICE-EXECUTION:BLOCKED:ADAPTER_ABSENT")


def version_snapshots():
    """Screen, unsaved changes, saves and whether the changed text is current."""
    values=[]
    for i,(name,(screen,dirty,saves,other)) in enumerate(zip(d.PHASES["versions"],(
            (1,0,0,False),(2,0,0,False),(2,1,0,True),(2,0,1,True),(2,1,1,False),(2,0,2,False),(6,0,2,False),
            (2,0,2,True),(6,0,2,True),(2,0,2,False),(1,0,2,False),(2,0,2,False)),strict=True),1):
        ready=name == "ready";text=(len(d.OTHER),d.OTHER_SUM) if other else (len(d.TEXT),d.TEXT_SUM)
        saved=((0,0,0),(2,len(d.OTHER),d.OTHER_SUM),(3,len(d.TEXT),d.TEXT_SUM))[saves]
        values.append(dict(READY=1,PRESENTED_GEN=i,FRAMES=i,TILES=i*d.TILES,KEYS=i*8,MOUSE=0,INPUT_ACKS=i*8,SAVE_ACKS=saves,
            SAVED_REVISION=saved[0],SAVED_BYTES=saved[1],SAVED_SUM=saved[2],SCREEN=screen,DRAFT_DIRTY=dirty,
            DRAFT_BYTES=0 if ready else text[0],DRAFT_SUM=0 if ready else text[1],OBJECT=d.U64_MAX if ready else 0,SCALE=1,ERRORS=0))
    return values


def conflict_snapshots():
    values=snapshots("keyboard")
    for i,(screen,dirty,saves,errors) in enumerate(((2,1,1,0),(10,1,1,1),(2,0,2,1),(2,0,3,1)),7):
        values.append(dict(values[5],PRESENTED_GEN=i,FRAMES=i,TILES=i*d.TILES,KEYS=i*8,INPUT_ACKS=i*8,SCREEN=screen,
            DRAFT_DIRTY=dirty,SAVE_ACKS=saves,ERRORS=errors))
        if saves < 3:values[-1].update(DRAFT_BYTES=len(d.OTHER),DRAFT_SUM=d.OTHER_SUM)
        if saves == 2:values[-1].update(SAVED_REVISION=3,SAVED_BYTES=len(d.OTHER),SAVED_SUM=d.OTHER_SUM)
        if saves == 3:values[-1].update(SAVED_REVISION=4)
    return values


def snapshots(case="normal"):
    if case == "versions":return version_snapshots()
    if case == "conflict":return conflict_snapshots()
    values=[]
    for i,name in enumerate(d.PHASES[case],1):
        ready=name in ("ready","deleted","confirm","purged","restored");editor=name == "editor";saved=case in d.WRITABLE_CASES and name in ("saved","list","reopened")
        length=0 if ready or editor else len(d.TEXT)
        keycount=i*8;mouse=6 if case == "normal" and i>1 else 0
        v=dict(READY=1,PRESENTED_GEN=i,FRAMES=i,TILES=i*d.TILES,KEYS=keycount,MOUSE=mouse,
               INPUT_ACKS=keycount+mouse,SAVE_ACKS=int(saved),SAVED_REVISION=4 if saved and case in d.PURGES else int(saved),
               SAVED_BYTES=len(d.TEXT) if saved else 0,SAVED_SUM=d.TEXT_SUM if saved else 0,
               SCREEN={"ready":1,"list":1,"restored":1,"deleted":8,"purged":8,"confirm":9}.get(name,2),DRAFT_DIRTY=int(name in ("editor","dirty")),
               DRAFT_BYTES=length,DRAFT_SUM=0 if ready else d.volume.FNV_OFFSET if editor else d.TEXT_SUM,
               OBJECT=d.U64_MAX if ready and name != "restored" else 0,SCALE=1,ERRORS=int(name == "readonly"))
        values.append(v)
    return values


def serial(case="normal"):
    text="\n".join((*d.BOOT,"MATERIAAL:MANIFEST:PASS",*d.GATES))+"\n";prefixes=[]
    text=text.replace("KS-02:PASS\n", "KS-02:PASS\n"+"\n".join(ACPI_DIAGNOSTICS)+"\n", 1)
    for value in snapshots(case):
        text+="MATERIAAL:SNAPSHOT:BEGIN\n"+"".join(f"MATERIAAL:{name}:{value[name]:020d}\n" for name in d.FIELDS)+"MATERIAAL:SNAPSHOT:END\n"
        prefixes.append(text.encode())
    text+="MATERIAAL:F12_BARRIER:00000000000000000001\nMATERIAAL:CONTROLLER:RELEASED\n"
    for slot in (3,0,7):text+=f"MATERIAAL:EXIT_SLOT:{slot:020d}\nMATERIAAL:EXIT_CODE:{0:020d}\nMATERIAAL:EXIT_STEP:{0:020d}\n"
    values=dict(DISK_READS=30,DISK_WRITES=12 if case in d.WRITABLE_CASES else 0,DISK_FLUSHES=2 if case in d.WRITABLE_CASES else 0,LIVE_PROCESSES=0,LIVE_HANDLES=0,FRAMES_RECOVERED=1)
    text+="".join(f"MATERIAAL:{name}:{values[name]:020d}\n" for name in d.FINAL_FIELDS)+"\n".join(d.END)+"\n"
    return text.encode(),prefixes


def frames(case="normal"):
    pixels=bytearray(d.WIDTH*d.HEIGHT*3);result={};x,y,_,_=d.ASSIGNED
    for i in range(12):
        at=((y+5)*d.WIDTH+x+5+i)*3;pixels[at:at+3]=bytes((10+i,20+i,30+i))
    for i,name in enumerate(d.PHASES[case],1):
        at=((y+10)*d.WIDTH+x+10)*3;pixels[at:at+3]=bytes((i*20,30,40))
        # Anchor the fixture to the editor, independently of the probe rectangle.
        at=((y+498)*d.WIDTH+x+34)*3;pixels[at:at+3]=bytes((i*20,40,50))
        if name in ("dirty","saved"):
            editor_x,editor_y,_,_=d.EDITOR
            at=((y+editor_y+14)*d.WIDTH+x+editor_x+6)*3;pixels[at:at+3]=b"abc"
        result[name]=b"P6\n800 600\n255\n"+pixels
    return result


class EditorPixelOracleTests(unittest.TestCase):
    def test_empty_truncated_or_escaping_regions_cannot_certify_pixels(self):
        pixels=d.ppm(frames()["dirty"])[2]
        for rect in ((0,0,0,1),(-1,0,1,1),(0,0,d.ASSIGNED[2]+1,1),
                     (0,d.ASSIGNED[3],1,1)):
            with self.subTest(rect=rect),self.assertRaises(ValueError):
                d.same_app_region(pixels,pixels,rect)
        for old,new in ((pixels[:-3],pixels),(pixels,pixels[:-3])):
            with self.assertRaises(ValueError):d.same_app_region(old,new,d.EDITOR)

    def test_revision_caption_can_change_with_real_visible_save_feedback(self):
        image=frames()
        updated=bytearray(image["saved"])
        header=len(b"P6\n800 600\n255\n")
        at=header+((d.ASSIGNED[1]+184)*d.WIDTH+d.ASSIGNED[0]+300)*3
        updated[at:at+3]=b"rev"
        image["saved"]=bytes(updated)
        d.validate_frames(image,"normal")
        d.validate_frames(image,"keyboard")

    def test_every_editor_edge_and_each_rgb_byte_remain_protected(self):
        image=frames();header=len(b"P6\n800 600\n255\n")
        x,y,w,h=d.EDITOR
        points=[(x,y),(x+w-1,y),(x,y+h-1),(x+w-1,y+h-1),
                (x+w//2,y),(x+w//2,y+h-1),(x,y+h//2),(x+w-1,y+h//2),(x+w//2,y+h//2)]
        for px,py in points:
            for channel in range(3):
                with self.subTest(pixel=(px,py),channel=channel):
                    bad=dict(image);updated=bytearray(bad["saved"])
                    at=header+((d.ASSIGNED[1]+py)*d.WIDTH+d.ASSIGNED[0]+px)*3+channel
                    updated[at]^=1;bad["saved"]=bytes(updated)
                    with self.assertRaisesRegex(ValueError,"Save changed rendered document"):
                        d.validate_frames(bad,"normal")

    def test_region_comparison_has_no_unchecked_row_or_column(self):
        old=d.ppm(frames()["dirty"])[2];new=bytearray(old)
        x,y,w,h=d.EDITOR
        # Complete byte slices are compared on every row. Exercise all rows
        # and columns independently, including both borders and every channel.
        points={(px,py) for py in range(y,y+h) for px in (x,x+w-1)}
        points.update((px,py) for px in range(x,x+w) for py in (y,y+h-1))
        for px,py in points:
            at=((d.ASSIGNED[1]+py)*d.WIDTH+d.ASSIGNED[0]+px)*3
            for channel in range(3):
                new[at+channel]^=1
                self.assertFalse(d.same_app_region(old,new,d.EDITOR),(px,py,channel))
                new[at+channel]^=1
        self.assertTrue(d.same_app_region(old,new,d.EDITOR))

    def test_revision_or_control_change_cannot_replace_visible_save_status(self):
        image=frames();header=len(b"P6\n800 600\n255\n")
        old=d.ppm(image["dirty"])[2];new=bytearray(image["saved"])
        x,y,w,h=d.SAVE_STATUS
        for row in range(d.ASSIGNED[1]+y,d.ASSIGNED[1]+y+h):
            start=(row*d.WIDTH+d.ASSIGNED[0]+x)*3;end=start+w*3
            new[header+start:header+end]=old[start:end]
        # Keep a legitimate metadata change and the existing changed control:
        # neither is the saved/dirty feedback region.
        at=header+((d.ASSIGNED[1]+184)*d.WIDTH+d.ASSIGNED[0]+300)*3
        new[at:at+3]=b"rev"
        # A change in the old sidebar-offset rectangle cannot count either.
        at=header+((d.ASSIGNED[1]+498)*d.WIDTH+d.ASSIGNED[0]+204)*3
        new[at:at+3]=b"rhs";image["saved"]=bytes(new)
        with self.assertRaisesRegex(ValueError,"visible status feedback"):
            d.validate_frames(image,"normal")


def text_disk(path, title=b"New document"):
    d.volume.create_image(path,"empty")
    raw=bytearray(path.read_bytes());v=d.volume
    version=dict(v.empty_version(),revision=1,length=len(d.TEXT),name=title,content_sum=d.TEXT_SUM,chunks=[0],sums=[d.TEXT_SUM])
    entries=[v.empty_entry() for _ in range(v.OBJECTS)]
    entries[0]=dict(v.empty_entry(),revision=1,request_id=9,created=1,modified=1,present=True,current=version)
    for i,sector in enumerate(v.encode_table(1,9,entries)):
        at=(v.FIRST+v.TABLE_SECTORS+i)*v.SECTOR;raw[at:at+v.SECTOR]=sector
    at=(v.FIRST+v.DATA_START)*v.SECTOR;raw[at:at+len(d.TEXT)]=d.TEXT
    path.write_bytes(raw);return bytes(raw)


class ConflictOracleTests(unittest.TestCase):
    def disk(self, kept):
        v=d.volume;texts=[text for _,text in kept]
        versions=[dict(v.empty_version(),revision=r,length=len(t),name=b"New document",content_sum=v.fnv(t),chunks=[i],
                       sums=[v.fnv(t)]) for i,(r,t) in enumerate(kept)]
        entries=[v.empty_entry() for _ in range(v.OBJECTS)]
        entries[0]=dict(v.empty_entry(),revision=kept[0][0],request_id=9,created=1,modified=1,present=True,
                        current=versions[0],history=versions[1:])
        def content(_, version):return texts[version["chunks"][0]]
        with patch.object(d,"granted_volume",return_value=b""),patch.object(v,"choose",return_value={"entries":entries}), \
             patch.object(v,"content",side_effect=content):
            return d.conflict_oracle(b"")

    def test_only_a_disk_with_all_three_texts_passes(self):
        good=[(4,d.TEXT),(3,d.OTHER),(2,d.ELSEWHERE)]
        self.assertEqual(self.disk(good)["revisions"],[4,3,2])
        for bad in (good[:1]+good[2:],good[:2],[(3,d.OTHER),(2,d.ELSEWHERE)],[(4,d.TEXT),(3,d.ELSEWHERE),(2,d.OTHER)]):
            with self.subTest(bad=bad),self.assertRaisesRegex(ValueError,"lost a version"):self.disk(bad)


class GrammarTests(unittest.TestCase):
    def test_complete_normal_and_readonly_transcripts(self):
        for case in d.FEATURES:
            parsed=d.transcript(serial(case)[0],case,final=True)
            self.assertTrue(parsed["finished"])
            self.assertEqual(list(d.phases(parsed,case,complete=True)),list(d.PHASES[case]))

    def test_acpi_boot_prefixes_are_incremental_and_never_finish(self):
        """The observed ACPI prefix and every partial boot record need more evidence."""
        raw=serial()[0]
        observed=raw[:raw.index(b"KS-03:PASS")]
        self.assertFalse(d.transcript(observed)["finished"])
        opening=raw[:raw.index((d.GATES[0]+"\n").encode())]
        for end in range(len(opening)+1):
            with self.subTest(end=end):
                parsed=d.transcript(opening[:end])
                self.assertFalse(parsed["finished"])
                self.assertEqual(parsed["gates"],[])
                self.assertEqual(parsed["snapshots"],[])
                with self.assertRaises(ValueError):
                    d.transcript(opening[:end],final=True)

    def test_acpi_boot_markers_are_exact_unique_and_in_position(self):
        """Malformed diagnostics cannot disappear or certify a different boot."""
        raw=serial()[0]
        acpi,device=((value+"\n").encode() for value in ACPI_DIAGNOSTICS)
        pair=acpi+device
        bare=raw.replace(pair,b"",1)
        alternatives={
            "missing pair":bare,
            "missing ACPI":raw.replace(acpi,b"",1),
            "missing device":raw.replace(device,b"",1),
            "duplicate ACPI":raw.replace(acpi,acpi+acpi,1),
            "duplicate device":raw.replace(device,device+device,1),
            "reversed pair":raw.replace(pair,device+acpi,1),
            "different ACPI":raw.replace(acpi,b"ACPI:DISCOVERY:MCFG_DMAR\n",1),
            "different device":raw.replace(device,b"DEVICE-EXECUTION:ALLOWED:ADAPTER_PRESENT\n",1),
            "before KS-02":bare.replace(b"KS-02:PASS\n",pair+b"KS-02:PASS\n",1),
            "after KS-03":bare.replace(b"KS-03:PASS\n",b"KS-03:PASS\n"+pair,1),
            "missing KS-03":raw.replace(b"KS-03:PASS\n",b"",1),
            "before handoff":pair+raw,
            "after final markers":raw+pair,
        }
        for name,altered in alternatives.items():
            for final in (False,True):
                with self.subTest(name=name,final=final),self.assertRaises(ValueError):
                    d.transcript(altered,final=final)
        for prefix in (acpi,device,pair):
            with self.subTest(prefix=prefix),self.assertRaises(ValueError):
                d.transcript(prefix)

    def test_partial_snapshot_is_never_ready(self):
        raw,prefixes=serial();at=prefixes[0].index(b"MATERIAAL:SNAPSHOT:END")
        self.assertEqual(d.transcript(raw[:at])["snapshots"],[])
        with self.assertRaises(ValueError):d.transcript(raw[:at],final=True)

    def test_missing_duplicate_reordered_unknown_and_oversized_fail(self):
        raw=serial()[0]
        alternatives=[raw.replace((d.GATES[0]+"\n").encode(),b"",1),raw.replace(b"MATERIAAL:READY:",b"MATERIAAL:BOGUS:",1),
                      raw.replace(b"MATERIAAL:SNAPSHOT:END\n",b"MATERIAAL:SNAPSHOT:END\nMATERIAAL:SNAPSHOT:END\n",1),
                      raw.replace(b"MATERIAAL:READY:00000000000000000001",b"MATERIAAL:READY:00000000000000000000",1),
                      raw.replace(b"MATERIAAL:FRAMES:00000000000000000002",b"MATERIAAL:FRAMES:00000000000000000001",1),
                      raw.replace(b"MATERIAAL:OBJECT:18446744073709551615",b"MATERIAAL:OBJECT:18446744073709551616",1),
                      raw+b"MATERIAAL:EXTRA\n",raw+b"\0",b"x"*(d.SERIAL_LIMIT+1)]
        for altered in alternatives:
            with self.subTest(altered=altered[:50]),self.assertRaises(ValueError):d.transcript(altered,final=True)

    def test_source_and_focus_gates_precede_actual_snapshots(self):
        raw=serial()[0]
        for gate in d.GATES:
            with self.subTest(gate=gate),self.assertRaises(ValueError):d.transcript(raw.replace((gate+"\n").encode(),b"",1),final=True)
        with self.assertRaises(ValueError):d.transcript(raw.replace((d.GATES[0]+"\n").encode(),(d.GATES[3]+"\n").encode(),1),final=True)

    def test_barrier_cannot_replace_list_then_real_reopen(self):
        raw,prefixes=serial();early=prefixes[3]+raw[len(prefixes[-1]):]
        with self.assertRaises(ValueError):d.transcript(early,final=True)
        with self.assertRaises(ValueError):d.transcript(raw.replace(b"MATERIAAL:F12_BARRIER:00000000000000000001",b"MATERIAAL:F12_BARRIER:00000000000000000002"),final=True)

    def test_readonly_rejects_any_write_or_commit(self):
        raw=serial("recover")[0]
        for old,new in [(b"MATERIAAL:DISK_WRITES:00000000000000000000",b"MATERIAAL:DISK_WRITES:00000000000000000001"),
                        (b"MATERIAAL:SAVE_ACKS:00000000000000000000",b"MATERIAAL:SAVE_ACKS:00000000000000000001")]:
            with self.assertRaises(ValueError):d.transcript(raw.replace(old,new,1),"recover",final=True)

    def test_qmp_script_is_only_correlated_hardware_actions_and_frames(self):
        directory=Path("/owned/generated/run")
        for case in d.FEATURES:
            trace=[{"request":r,"response":{"return":{},"id":r["id"]}} for r in d.qmp_requests(directory,case)]
            d.validate_qmp(trace,directory,case)
            bad=copy.deepcopy(trace);bad[-1]["request"]={"execute":"human-monitor-command","arguments":{"command-line":"write_memory"},"id":len(trace)}
            with self.assertRaises(ValueError):d.validate_qmp(bad,directory,case)
            bad=copy.deepcopy(trace);bad[0]["response"]["id"]=True
            with self.assertRaises(ValueError):d.validate_qmp(bad,directory,case)
            bad=copy.deepcopy(trace);bad[-1]["response"]={"error":{"class":"Failure"},"id":len(trace)}
            with self.assertRaises(ValueError):d.validate_qmp(bad,directory,case)

    def test_keyboard_case_reaches_the_same_document_stages_without_pointer_events(self):
        directory=Path("/owned/generated/run")
        groups=d.qmp_groups(directory,"keyboard")
        self.assertEqual([name for name,_ in groups],["ready","editor","dirty","saved","list","reopened","close"])
        requests=[request for _,group in groups for request in group]
        self.assertFalse(any(request["execute"] == "input-send-event" for request in requests))
        self.assertEqual(groups[1][1][0]["arguments"]["keys"],[{"type":"qcode","data":"ret"}])
        self.assertEqual(d.FEATURES["keyboard"],d.FEATURES["normal"])
        self.assertEqual(d.PHASES["keyboard"],d.PHASES["normal"])

    def test_actual_frame_checks_reject_identical_wrong_geometry_and_chrome(self):
        image=frames();d.validate_frames(image,"normal")
        bad=dict(image);bad["editor"]=bad["ready"]
        with self.assertRaises(ValueError):d.validate_frames(bad,"normal")
        bad=dict(image);bad["saved"]=bad["saved"].replace(b"800 600",b"400 600",1)
        with self.assertRaises(ValueError):d.validate_frames(bad,"normal")
        bad=dict(image);data=bytearray(bad["saved"]);data[-1]^=1;bad["saved"]=bytes(data)
        with self.assertRaises(ValueError):d.validate_frames(bad,"normal")
        bad=dict(image);data=bytearray(bad["saved"]);header=len(b"P6\n800 600\n255\n");data[header+((d.ASSIGNED[1]+d.EDITOR[1]+6)*800+d.ASSIGNED[0]+d.EDITOR[0]+6)*3]^=1;bad["saved"]=bytes(data)
        with self.assertRaises(ValueError):d.validate_frames(bad,"normal")

    def test_independent_disk_checks_actual_text_and_scope(self):
        with tempfile.TemporaryDirectory() as name:
            raw=text_disk(Path(name)/"volume.img")
            self.assertEqual(d.disk_oracle(raw)["length"],14)
            self.assertEqual(d.disk_oracle(raw)["name"],"New document")
            wrong=text_disk(Path(name)/"wrong.img", b"Nieuw document")
            with self.assertRaisesRegex(ValueError,"Stored bytes/name/revision"):
                d.disk_oracle(wrong)
            bad=bytearray(raw);bad[0]^=1
            with self.assertRaises(ValueError):d.disk_oracle(bytes(bad))
            bad=bytearray(raw);bad[(d.volume.FIRST+d.volume.DATA_START)*d.volume.SECTOR]^=1
            with self.assertRaises(ValueError):d.disk_oracle(bytes(bad))


class ArtifactTests(unittest.TestCase):
    def setUp(self):
        self.temporary=tempfile.TemporaryDirectory();self.addCleanup(self.temporary.cleanup);self.root=Path(self.temporary.name)
        stack=ExitStack();self.addCleanup(stack.close)
        stack.enter_context(patch.object(d,"ROOT",self.root));stack.enter_context(patch.object(f,"ROOT",self.root))
        self.build=self.root/"build/fixture";(self.build/"users/materiaal").mkdir(parents=True);(self.build/"esp/EFI/BOOT").mkdir(parents=True)
        images=[];apps=[]
        for i,name in enumerate(d.NAMES):
            path=self.build/f"users/materiaal/{name}.elf";path.write_bytes(user_elf(i));images.append(path.read_bytes())
            apps.append({"name":name,"sha256":d.sha256(path),"elf":d.inspect_user(path)})
        (self.build/"esp/kernel.elf").write_bytes(b"HOST_ONLY_KERNEL_FIXTURE"+b"".join(images));(self.build/"esp/EFI/BOOT/BOOTX64.EFI").write_bytes(b"HOST_ONLY_LOADER")
        self.artifact={"passed":True,"native_runtime_performed":False,"probe_controller":True,"apps":apps}
        self.manifest={"kernel_feature":d.FEATURES["normal"],"loader_feature":"framebuffer","source_fingerprint_version":3,"source_sha256":"a"*64,
                       "sdk_runtime":False,"document_session":False,"materiaal":self.artifact,
                       "kernel":{"sha256":d.sha256(self.build/"esp/kernel.elf")},"loader":{"sha256":d.sha256(self.build/"esp/EFI/BOOT/BOOTX64.EFI")}}
        d.publish_json(self.build/"manifest.json",self.manifest);d.publish_json(self.build/"users/materiaal/build-report.json",self.artifact)

    def run_fixture(self,case="normal",*,portable=False):
        directory=self.build/f"run/materiaal-{case}-fixture";(directory/"inputs").mkdir(parents=True)
        qmp_dir=Path(".") if portable else directory
        shutil.copytree(self.build/"esp",directory/"esp")
        for name in d.NAMES:shutil.copyfile(self.build/f"users/materiaal/{name}.elf",directory/f"inputs/{name}.elf")
        manifest=copy.deepcopy(self.manifest);manifest["kernel_feature"]=d.FEATURES[case]
        d.publish_json(directory/"inputs/manifest.json",manifest);d.publish_json(directory/"inputs/build-report.json",self.artifact)
        for name in ("OVMF_CODE.fd","OVMF_VARS.template.fd","OVMF_VARS.fd","VGA.rom"):(directory/name).write_bytes(b"HOST_ONLY_FIRMWARE")
        raw,prefixes=serial(case);(directory/"serial.txt").write_bytes(raw);(directory/"stderr.txt").write_bytes(b"")
        for name,data in frames(case).items():(directory/f"{name}.ppm").write_bytes(data)
        trace=[{"request":r,"response":{"return":{},"id":r["id"]}} for r in d.qmp_requests(qmp_dir,case)];d.publish_json(directory/"qmp-trace.json",trace)
        if case in d.WRITABLE_CASES:d.volume.create_image(directory/"volume.before.img","empty")
        else:text_disk(directory/"volume.before.img")
        text_disk(directory/"volume.after.img");shutil.copyfile(directory/"volume.after.img",directory/"volume.img")
        names={"esp/kernel.elf","esp/EFI/BOOT/BOOTX64.EFI","OVMF_CODE.fd","OVMF_VARS.template.fd","VGA.rom","inputs/manifest.json","inputs/build-report.json"}|{f"inputs/{name}.elf" for name in d.NAMES}
        report={"scope":"HOST_ONLY_FIXTURE","passed":True,"case":case,"source_sha256":"a"*64,"source_fingerprint_version":3,"raw_qemu_exit":33,"timed_out":False,
                "kernel_feature":d.FEATURES[case],"profile":"pc-q35-8.2/qemu64/TCG/1CPU/256MiB/VGA/PS2",
                "qemu_entry_sha256":"b"*64,"qemu_implementation_sha256":"c"*64,"parent_run":None,
                "cwd":str(directory),"qemu_entry_path":"qemu","machine":"pc-q35-8.2","qmp_transport":"pipe","frozen_artifacts":{name:d.sha256(directory/name) for name in names},
                "stdout":raw.decode(),"before_sha256":d.sha256(directory/"volume.before.img"),"after_sha256":d.sha256(directory/"volume.after.img"),"stages":[]}
        if portable:
            run=directory.relative_to(self.build).as_posix()
            report.update(cwd=run,run_directory=run,build_directory="build/fixture",
                          qemu_entry_path="qemu-system-x86_64",qemu_implementation_path="qemu-real")
        report["command"]=d.qemu_arguments(report["qemu_entry_path"],"pc-q35-8.2","pipe",case)
        for name,prefix,snapshot in zip(d.PHASES[case],prefixes,snapshots(case)):
            qmp_index=next(r["id"] for r in d.qmp_requests(qmp_dir,case) if r["execute"] == "screendump" and r["arguments"]["filename"] == str(qmp_dir/f"{name}.ppm"))
            report["stages"].append({"phase":name,"snapshot":snapshot,"serial_size":len(prefix),"serial_sha256":hashlib.sha256(prefix).hexdigest(),"qmp_index":qmp_index})
        report["artifact_sha256"]=d.artifact_hashes(directory);d.publish_json(directory/"result.json",report)
        return directory,report

    def test_exact_build_and_all_frozen_run_proof_replays(self):
        d.validate_build(self.build,"a"*64,"normal")
        for case in ("normal","keyboard"):
            directory,report=self.run_fixture(case)
            self.assertEqual(d.replay(report,directory,"a"*64)["disk"]["length"],14)

    def test_portable_recovery_replays_only_the_named_build_run_and_local_frames(self):
        parent,_=self.run_fixture(portable=True)
        directory,report=self.run_fixture("recover",portable=True)
        report["parent_run"]=parent.relative_to(self.build).as_posix()
        d.replay(report,directory,"a"*64)
        for field,value in (("parent_run",str(parent)),("parent_run","run/../"+report["parent_run"]),
                            ("run_directory","run/other"),("cwd",str(directory)),
                            ("build_directory","build/other"),("qemu_implementation_path","/host/qemu")):
            with self.subTest(field=field,value=value),self.assertRaises(ValueError):
                d.replay({**report,field:value},directory,"a"*64)
        trace=d.load_json(directory/"qmp-trace.json")
        dump=next(t["request"] for t in trace if t["request"]["execute"]=="screendump")
        dump["arguments"]["filename"]="../"+dump["arguments"]["filename"]
        d.publish_json(directory/"qmp-trace.json",trace)
        report["artifact_sha256"]=d.artifact_hashes(directory)
        with self.assertRaises(ValueError):
            d.replay(report,directory,"a"*64)

    def test_stale_source_changed_elf_and_nonembedded_binary_fail(self):
        with self.assertRaises(ValueError):d.validate_build(self.build,"b"*64,"normal")
        path=self.build/f"users/materiaal/{d.NAMES[0]}.elf";path.write_bytes(path.read_bytes()+b"changed")
        with self.assertRaises(ValueError):d.validate_build(self.build,"a"*64,"normal")

    def test_report_cannot_replace_serial_exit_qmp_prefix_or_capture_hash(self):
        directory,report=self.run_fixture()
        for key,value in [("stdout",report["stdout"].replace("MATERIAAL:SAVED_BYTES:","MATERIAAL:FORGED:")),("raw_qemu_exit",0),("timed_out",True)]:
            bad=copy.deepcopy(report);bad[key]=value
            with self.subTest(key=key),self.assertRaises(ValueError):d.replay(bad,directory,"a"*64)
        bad=copy.deepcopy(report);bad["stages"][-1]["serial_sha256"]="0"*64
        with self.assertRaises(ValueError):d.replay(bad,directory,"a"*64)
        (directory/"reopened.ppm").write_bytes((directory/"ready.ppm").read_bytes())
        with self.assertRaises(ValueError):d.replay(report,directory,"a"*64)

    def test_cold_parent_is_recomputed_and_cannot_be_user_image(self):
        directory,report=self.run_fixture();image,_=d.parent_run(directory,self.build,"a"*64);self.assertEqual(image,directory/"volume.after.img")
        (directory/"serial.txt").write_bytes(b"MATERIAAL:CASE:PASS\n")
        with self.assertRaises(ValueError):d.parent_run(directory,self.build,"a"*64)
        with self.assertRaises(ValueError):d.parent_run(self.root,self.build,"a"*64)

    def test_active_qemu_disk_cannot_differ_from_checked_after_image(self):
        directory,report=self.run_fixture()
        image=directory/"volume.img";image.write_bytes(b"X"+image.read_bytes()[1:])
        # Even a refreshed generic file-hash sidecar cannot substitute a good
        # afterimage for the file named in QEMU's actual disk argument.
        report["artifact_sha256"]=d.artifact_hashes(directory)
        with self.assertRaises(ValueError):d.replay(report,directory,"a"*64)

    def test_capture_cannot_use_validly_hashed_final_serial_as_old_phase(self):
        directory,report=self.run_fixture();raw,prefixes=serial()
        for late in (raw,prefixes[-1],prefixes[1]):
            bad=copy.deepcopy(report)
            for stage in bad["stages"]:
                stage["serial_size"]=len(late);stage["serial_sha256"]=hashlib.sha256(late).hexdigest()
            with self.subTest(length=len(late)),self.assertRaises(ValueError):d.replay(bad,directory,"a"*64)

    def test_cold_offline_replay_requires_recomputed_normal_byte_chain(self):
        parent,_=self.run_fixture();directory,report=self.run_fixture("recover")
        with self.assertRaises(ValueError):d.replay(report,directory,"a"*64)
        report["parent_run"]=str(parent);d.replay(report,directory,"a"*64)
        bad=copy.deepcopy(report);bad["parent_run"]=str(directory)
        with self.assertRaises(ValueError):d.replay(bad,directory,"a"*64)
        bad=copy.deepcopy(report);bad["qemu_entry_sha256"]="d"*64
        with self.assertRaises(ValueError):d.replay(bad,directory,"a"*64)
        (parent/"volume.after.img").write_bytes(b"X"+(parent/"volume.after.img").read_bytes()[1:])
        with self.assertRaises(ValueError):d.replay(report,directory,"a"*64)

    def test_fatal_diagnostics_get_only_one_second_grace_and_no_success(self):
        directory=self.build/"run/diagnostic";directory.mkdir(parents=True)
        p=Mock();p.poll.return_value=None
        (directory/"serial.txt").write_bytes(b"MATERIAAL:TIMEOUT_SLOT:00000000000000000000\n")
        d.diagnostic_exit_grace(p,directory);p.wait.assert_called_once_with(timeout=1.0)
        p=Mock();p.poll.return_value=None;p.wait.side_effect=d.subprocess.TimeoutExpired("qemu",1)
        d.diagnostic_exit_grace(p,directory);p.wait.assert_called_once_with(timeout=1.0)
        (directory/"serial.txt").write_bytes(b"BOOT:EBS_OK\n")
        p=Mock();p.poll.return_value=None;d.diagnostic_exit_grace(p,directory);p.wait.assert_not_called()
        with self.assertRaises(ValueError):d.transcript(b"MATERIAAL:FAIL:TIMEOUT\n",final=True)

    def test_guest_timeout_diagnostics_are_structured_but_never_success(self):
        raw = (
            b"MATERIAAL:TIMEOUT_SLOT:00000000000000000000\n"
            b"MATERIAAL:AT:00000000000000000408\n"
            b"MATERIAAL:VALUE:00000000000000000001\n"
            b"MATERIAAL:AT:00000000000000000496\n"
            b"MATERIAAL:VALUE:00000000000000001608\n"
            b"MATERIAAL:FAIL:TIMEOUT\n"
        )
        diagnostics = d.guest_diagnostics(raw)
        self.assertEqual(diagnostics, {
            "guest_timeout": True,
            "guest_failure": True,
            "slots": [{"slot": 0, "words": [
                {"offset": 408, "value": 1}, {"offset": 496, "value": 1608},
            ]}],
        })
        with self.assertRaises(ValueError):
            d.transcript(raw, final=True)
        with self.assertRaises(ValueError):
            d.guest_diagnostics(b"MATERIAAL:TIMEOUT_SLOT:00000000000000000008\n")
        with self.assertRaises(ValueError):
            d.guest_diagnostics(
                b"MATERIAAL:TIMEOUT_SLOT:00000000000000000000\n"
                b"MATERIAAL:AT:00000000000000000041\n"
            )

    def test_symlink_hardlink_and_outside_build_paths_fail(self):
        image=self.build/"users/materiaal/desktop-init.elf";other=self.root/"outside";other.mkdir();os.link(image,other/"hard")
        with self.assertRaises(ValueError):d.validate_build(self.build,"a"*64,"normal")
        with self.assertRaises(ValueError):d.build_path(self.root/"personal")
        link=self.build/"linked";link.symlink_to(other,target_is_directory=True)
        with self.assertRaises(ValueError):d.build_path(link)

    def test_final_image_errors_publish_failed_reports(self):
        firmware=self.root/"firmware";firmware.write_bytes(b"HOST_ONLY_FIRMWARE")
        qemu=self.root/"qemu";qemu.write_bytes(b"HOST_ONLY_QEMU")
        real_check=d.check_image
        for failure in ("geometry", "hardlink", "oserror"):
            with self.subTest(failure=failure), ExitStack() as stack:
                stack.enter_context(patch.object(d,"source_hash",return_value="a"*64))
                stack.enter_context(patch.object(d,"qemu_machine",return_value="pc-q35-8.2"))
                stack.enter_context(patch.object(d,"environment",return_value={"PATH":""}))
                stack.enter_context(patch.object(d.shutil,"which",return_value=str(qemu)))
                stack.enter_context(patch.object(d,"firmware",return_value=(firmware,firmware)))
                stack.enter_context(patch.object(d,"external_file",side_effect=lambda path,limit:path))
                stack.enter_context(patch.object(d.subprocess,"check_output",return_value="HOST_ONLY"))
                checks=[];reports=[]
                real_publish_json=d.publish_json
                def capture_report(path,value):
                    if path.name == "result.json":reports.append(value)
                    real_publish_json(path,value)
                stack.enter_context(patch.object(d,"publish_json",side_effect=capture_report))
                def check(image):
                    checks.append(image)
                    if failure == "oserror" and len(checks) == 2:
                        raise OSError("image unavailable")
                    real_check(image)
                stack.enter_context(patch.object(d,"check_image",side_effect=check))
                def launch(*args,**kwargs):
                    # Model a late error after an earlier passing result.
                    reports[-1]["passed"]=True
                    image=Path(kwargs["cwd"])/"volume.img"
                    if failure == "geometry":image.write_bytes(b"invalid")
                    if failure == "hardlink":
                        outside=self.root/"linked-image";os.link(image,outside)
                    raise OSError(f"launch failed in {self.build}")
                stack.enter_context(patch.object(d.subprocess,"Popen",side_effect=launch))
                report=d.run_materiaal_probe(build_directory=self.build,vga_rom=firmware)
                self.assertFalse(report["passed"])
                self.assertIn("disk_error",report)
                self.assertNotIn("volume.img",report["artifact_sha256"])
                self.assertEqual(d.load_json(self.build/report["run_directory"]/"result.json"),report)
                self.assertNotIn(str(self.root),str(report))
                self.assertEqual(report["command"][0],qemu.name)
                self.assertEqual(report["cwd"],report["run_directory"])
                self.assertEqual(d.load_json(self.build/"materiaal-probe-report.json"),report)
                if failure == "oserror":self.assertEqual(report["disk_error"],"image unavailable")
                if failure == "hardlink":(self.root/"linked-image").unlink()

    def test_failed_preflight_retires_old_pass_without_launch(self):
        d.publish_json(self.build/"materiaal-probe-report.json",{"passed":True})
        with patch.object(d,"source_hash",return_value="b"*64),patch.object(d.subprocess,"Popen") as launch:
            with self.assertRaises(ValueError):d.run_materiaal_probe(build_directory=self.build,vga_rom=self.root/"not-used")
            launch.assert_not_called()
        self.assertIs(d.load_json(self.build/"materiaal-probe-report.json")["passed"],False)



class SparseFrameCounters(unittest.TestCase):
    """SUR1 sparse frames: full first frame, then at least the final tile."""

    def test_sparse_counts_accepted_and_incomplete_first_frame_rejected(self):
        values=snapshots()
        for i,value in enumerate(values):
            value["TILES"]=d.TILES+i
        previous=None
        for value in values:
            d.snapshot_checks(value,previous,"normal")
            previous=value
        first=dict(values[0],TILES=d.TILES-1)
        with self.assertRaisesRegex(ValueError,"Invalid actual frame/counter snapshot"):
            d.snapshot_checks(first,None,"normal")
        # Passes the cumulative bound on its own, so only the inter-snapshot
        # rule (at least one tile per newly presented frame) can reject it.
        before=dict(values[0],TILES=d.TILES+100)
        stale=dict(values[1],TILES=d.TILES+100)
        d.snapshot_checks(stale,None,"normal")
        with self.assertRaisesRegex(ValueError,"Repeated/stale/incomplete presented frame"):
            d.snapshot_checks(stale,before,"normal")


class FrO03Chain(unittest.TestCase):
    """Skeleton oracle for the FR-O03 cold disk chain (no QEMU)."""
    def version(self, revision, chunks, name=b"Nieuw document"):
        return {"revision": revision, "length": len(d.TEXT), "name": name, "chunks": list(chunks)}

    def entry(self, present, current=None, history=()):
        return {"present": present, "current": current or {"revision": 0, "length": 0, "name": b"", "chunks": []},
                "history": list(history)}

    def table(self, first, *rest):
        empty = self.entry(False)
        return {"entries": [first, *rest] + [empty] * (4 - 1 - len(rest))}

    def test_delete_undelete_purge_chain(self):
        saved = self.version(1, [7])
        normal = self.table(self.entry(True, saved))
        deleted = self.table(self.entry(False, history=[saved]))
        restored = self.table(self.entry(True, self.version(3, [7])))
        stored = {(7,): d.TEXT}
        read = lambda v: stored[tuple(v["chunks"])]
        self.assertEqual(d.fr_o03_check("delete", normal, deleted, read, read)["history"], 1)
        self.assertEqual(d.fr_o03_check("undelete", deleted, restored, read, read)["sha256"],
                         hashlib.sha256(d.TEXT).hexdigest())
        purged = self.table(self.entry(True, self.version(4, [7])))
        self.assertEqual(d.fr_o03_check("purge", deleted, purged, read, read)["reused"], 1)
        purged["entries"][0]["current"]["revision"] = 1
        with self.assertRaisesRegex(ValueError, "Unexpected revision after PURGE"):
            d.fr_o03_check("purge", deleted, purged, read, read)

    def test_purge_rejects_an_incorrect_save_ack_even_between_valid_frames(self):
        frames = snapshots("purge")
        self.assertEqual(frames[-2]["SAVE_ACKS"], 1)
        for revision in (1, 3, 5):
            with self.subTest(revision=revision), self.assertRaisesRegex(ValueError, "Wrong actual save response"):
                d.snapshot_checks(dict(frames[-2], SAVED_REVISION=revision), frames[-3], "purge")

    def test_chain_refuses_wrong_bytes_no_reuse_and_pending_keys(self):
        saved = self.version(1, [7])
        deleted = self.table(self.entry(False, history=[saved]))
        restored = self.table(self.entry(True, self.version(3, [8])))
        stored = {(7,): d.TEXT, (8,): d.TEXT[:-1] + b"X"}
        read = lambda v: stored[tuple(v["chunks"])]
        with self.assertRaises(Exception):
            d.fr_o03_check("undelete", deleted, restored, read, read)
        stored[(9,)] = d.TEXT
        for after in (self.table(self.entry(True, self.version(4, [9]))),  # no chunk reuse
                      self.table(self.entry(True, self.version(4, [7]), [saved])),  # history kept
                      self.table(self.entry(False), self.entry(True, self.version(1, [7])))):  # other slot
            with self.assertRaises(Exception):
                d.fr_o03_check("purge", deleted, after, read, read)
        with patch.dict(d.FR_O03_ROW_TABS, {"material": None}), self.assertRaises(Exception):
            d.fr_o03_keys("delete")
        self.assertEqual(d.fr_o03_keys("delete"), (("deleted", (("tab",),) * 4 + (("delete",), ("alt", "r"))),))
        self.assertEqual(d.fr_o03_keys("undelete"), (("deleted", (("alt", "r"),)), ("restored", (("ret",),))))
        purge = dict(d.fr_o03_keys("purge"))
        self.assertEqual(list(purge), list(d.PHASES["purge"][1:]))
        self.assertEqual(purge["confirm"] + purge["purged"], (("shift", "delete"), ("tab",), ("ret",)))
        self.assertEqual([name for name, _ in d.qmp_groups(Path("/x"), "undelete")], ["ready", "deleted", "restored", "close"])
        every = dict(d.fr_o03_keys("purge-all"))
        self.assertEqual(every.pop("confirm"), (("shift", "tab"), ("ret",)))
        purge.pop("confirm")
        self.assertEqual(every, purge)
        self.assertEqual(d.FR_O03_PARENTS["undelete"], "delete")

    def test_versions_compare_restore_and_undo_that_restore(self):
        raw, _ = serial("versions")
        self.assertEqual(list(d.phases(d.transcript(raw, "versions", final=True), "versions", complete=True)),
                         list(d.PHASES["versions"]))
        self.assertEqual([name for name, _ in d.fr_o03_keys("versions")], list(d.PHASES["versions"][1:]))
        frames = snapshots("versions")
        for changed in (dict(SAVED_REVISION=4), dict(SAVED_SUM=d.OTHER_SUM), dict(SCREEN=9), dict(SAVE_ACKS=3)):
            with self.subTest(changed=changed), self.assertRaises(ValueError):
                d.snapshot_checks(dict(frames[-1], **changed), frames[-2], "versions")
        # The changed text on the compared screen is a different phase.
        self.assertFalse(d.phase_matches("compared", frames[8], "versions"))
        stored = {(7,): d.TEXT, (8,): d.OTHER}
        read = lambda v: stored[tuple(v["chunks"])]
        before = self.table(self.entry(True, self.version(1, [7])))
        good = self.entry(True, self.version(5, [7]), [self.version(4, [8]), self.version(1, [7])])
        self.assertEqual(d.fr_o03_check("versions", before, self.table(good), read, read)["revisions"], [5, 4, 1])
        for bad in (self.entry(True, self.version(3, [7]), [self.version(2, [8]), self.version(1, [7])]),  # nothing restored
                    self.entry(True, self.version(5, [7]), [self.version(4, [8])]),  # first version lost
                    self.entry(True, self.version(5, [8]), [self.version(4, [8]), self.version(1, [7])])):  # wrong text
            with self.assertRaisesRegex(ValueError, "did not keep"):
                d.fr_o03_check("versions", before, self.table(bad), read, read)
        with self.assertRaisesRegex(ValueError, "Another object"):
            d.fr_o03_check("versions", before, self.table(good, self.entry(True, self.version(1, [7]))), read, read)


if __name__ == "__main__":unittest.main()
