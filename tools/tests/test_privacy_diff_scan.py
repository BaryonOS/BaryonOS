"""Tests for tools/privacy_diff_scan.py.

Every value below is synthetic and assembled at run time, so this file itself never
contains a literal that looks like personal data (owner decision of 2 December 2026).
"""

import contextlib
import io
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import privacy_diff_scan as scan  # noqa: E402

try:
    from cryptography import x509
    from cryptography.hazmat.primitives import hashes, serialization
    from cryptography.hazmat.primitives.asymmetric import ec, ed25519, rsa
except ImportError:  # the fixed fixture below still covers PKCS#8
    x509 = None


HOME = "/" + "home" + "/" + "zq" + "synth"
WIN = "C:" + "\\" + "Users" + "\\" + "Zq" + "synth"
MAC = ":".join(["08", "1b", "2c", "3d", "4e", "5f"])
PRIVATE = ".".join(["10", "203", "0", "2"])
SERIAL = "Ser" + "ial" + "_number = " + "AB12" + "CD34" + "EF"
KEY = "-----BEGIN " + "OPENSSH " + "PRIVATE KEY-----"
# A synthetic Ed25519 PKCS#8 PrivateKeyInfo (RFC 8410 layout) with a counting-byte key, never a real key.
DER_PKCS8 = bytes.fromhex("302e020100300506032b657004220420") + bytes(range(32))
ELF_OBJECT = b"\x7fELF\x02\x01\x01" + b"\x00" * 9 + b"debug " + HOME.encode() + b"/src/lib.rs\x00"


def rules(text, path="docs/x.md", entries=(), denylist=()):
    return scan.scan_line(path, text, list(entries), list(denylist))


class Rules(unittest.TestCase):
    def test_each_rule_flags_a_synthetic_value(self):
        for text, rule in ((f"run in {HOME}/projects", "home-path"), (f"{WIN}\\repo", "windows-user-path"),
                           ("/" + "Users/" + "Zqsynth/repo", "macos-user-path"), (f"nic {MAC}", "mac-address"),
                           (f"gateway {PRIVATE}", "private-ip"), (SERIAL, "serial-field"), (KEY, "key-material")):
            with self.subTest(rule=rule):
                self.assertEqual(rules(text), [rule])

    def test_a_computer_model_is_found_in_records_only(self):
        models = ["Ry" + "zen 5 1234X", "Ry" + "zen AI 9 HX 123", "Co" + "re i7-1234U", "Co" + "re(TM) Ultra 7 123H",
                  "Rad" + "eon RX 1234 XT", "Rad" + "eon RX1234XT", "Ge" + "Force RTX 1234", "GT" + "X 1234",
                  "Ry" + "zen(TM) 5 1234X", "Ry" + "zen-5-1234", "Co" + "re™ i7 1234U", "i" + "7-12345K", "Rad" + "eon 123M",
                  "i" + "7-1234G7", "Co" + "re i7-1234G7", "Rad" + "eon RX 123"]
        for text in models:
            with self.subTest(text=text):
                for folder in ("verification/x", "history", "progress/assessments", "handoffs/a"):
                    self.assertEqual(rules(f"measured on {text}, one run", f"docs/{folder}/a.md"), ["computer-model"])
                for path in ("crates/cpu/src/lib.rs", "docs/drivers/HARDWARE-TARGETS.md", "docs/driver-knowledge/GPU.md"):
                    self.assertEqual(rules(text, path), [])
        for text in ("AMD EPYC 7763 64-Core Processor", "Ry" + "zen", "a Rad" + "eon driver", "GTX", "RTX 2026", "NET:RX 1026", "RX1619",
                     "one local x86-64 computer", "-cpu EPYC-Rome"):
            with self.subTest(text=text):
                self.assertEqual(rules(text, "docs/verification/x/README.md"), [])
        allowed = [{"rule": "computer-model", "paths": ["docs/verification/x/README.md"]}]
        self.assertEqual(rules(models[0], "docs/verification/x/README.md", allowed), [])
        self.assertEqual(rules(models[0], "docs/verification/y/README.md", allowed), ["computer-model"])

    def test_padded_artifact_keys_keep_the_complete_match(self):
        pattern, = scan.RULES["key-material"]
        assignment = "Private" + "Key = " + "A" * 43 + "="
        for padding in ("", "\n", "\n" * 4096, " \t\r\n\n\n  "):
            with self.subTest(length=len(padding)):
                value = padding + assignment
                text = "header\n" + value + "\n\n" + assignment
                self.assertEqual([m.group() for m in pattern.finditer(text)],
                                 [value, "\n" + assignment])
        self.assertNotIn("key-material", rules("ordinary text " + assignment))

    def test_generic_and_synthetic_values_pass(self):
        for text in ("/home/agent/x", "/home/claude/x", "/home/runner/work", "/home/<user>/x",
                     "C:\\Users\\Public\\x", "C:\\Users\\%USERNAME%\\x", "/Users/Shared/x",
                     "mac " + ":".join(["52", "54", "00", "12", "34", "56"]), "127.0.0.1:8090", "version 10.0",
                     "serial=" + "VOL" + "-SYSTEM-TEST", "serial=" + "NOS-" + "B03-STORE", "serial=" + "BOS-" + "B03-STORE", "-serial stdio", "mac " + ":".join(["02", "00", "00", "aa", "bb", "cc"]), ".".join(["10", "0", "2", "15"]) + " slirp guest", "ser" + "ial = tracecase(\"x\")", "serial_number: XXXXXXXX", "192.0.2.15", "an ordinary line"):
            with self.subTest(text=text):
                self.assertEqual(rules(text), [])

    def test_escaped_windows_path_is_found(self):
        self.assertEqual(rules(WIN.replace("\\", "\\\\")), ["windows-user-path"])


class RustSerialFields(unittest.TestCase):
    NAME = "ser" + "ial"
    VALUE = "AB12" + "CD34" + "EF"

    def test_reading_a_field_passes_in_rust_only(self):
        for text in (f"let {self.NAME} = self.identity.serial;", f"Disk {{ {self.NAME}: found.serial, size }}",
                     f"{self.NAME}_number: self.disk.serial_number,"):
            with self.subTest(text=text):
                self.assertEqual(rules(text, "drivers/nvme/src/lib.rs"), [])
                self.assertEqual(rules(text, "docs/disk.md"), ["serial-field"])

    def test_values_in_rust_are_still_found(self):
        low = self.VALUE.lower()
        for text in (f'let {self.NAME} = "{self.VALUE}";', f'let {self.NAME} = "{low}";', f"// {self.NAME}: {self.VALUE}",
                     f"// {self.NAME}: {low}", f'{self.NAME}: "{low}.serial"', f"{self.NAME}: {self.VALUE}.serial",
                     f"{self.NAME}: self.{low}", f"{self.NAME}: disk.serial.{low}", f"{self.NAME}: disk.serial-{low}",
                     f'{self.NAME}: self.identity.serial, // {self.NAME}: {self.VALUE}',
                     f'({self.NAME}: found.serial, id_{self.NAME}: "{self.VALUE}")',
                     f'let same_{self.NAME} = disk.serial == "{self.VALUE}";', f"// {self.NAME}: disk.serial = {self.VALUE}",
                     f"// {self.NAME}: disk.serial: {self.VALUE}", f"// {self.NAME}: disk.serial {self.VALUE}",
                     f"// {self.NAME}: {low}.serial", f"{self.NAME}: disk0.serial,",
                     f'{self.NAME}: a.serial, b.{self.NAME}: "{self.VALUE}"'):
            with self.subTest(text=text):
                self.assertEqual(rules(text, "drivers/nvme/src/lib.rs"), ["serial-field"])

class PythonSerialExpressions(unittest.TestCase):
    PRELUDE = ("MANIFESTS = b'NET:MANIFEST:PASS\\nWINDOW:MANIFEST:PASS\\n'\n"
               "STARTING = record(IPV4=0, GATEWAY=0, PREFIX=0, LEASES=0)\n")
    EXPRESSION = "ser" + "ial = MANIFESTS + STARTING + record()"
    VALUE = "AB12" + "CD34" + "EF"

    def source_rules(self, body, path="tools/probe.py", prelude=PRELUDE):
        data = (prelude + body).encode() if isinstance(body, str) else prelude.encode() + body
        names = scan.python_serial_names(path, data)
        return [rule for number, line in enumerate(scan._text(data), 1)
                for rule in scan.scan_line(path, line, [], [], names.get(number, ()))]

    def test_composed_console_buffers_from_the_historical_commit_pass(self):
        truncated = "ser" + 'ial = MANIFESTS + record()[:-len(b"NET:STATUS:END\\n")]'
        for expression in (self.EXPRESSION, truncated):
            with self.subTest(expression=expression):
                body = "def check():\n    " + expression + "\n"
                self.assertEqual(self.source_rules(body), [])
                # Without a complete parsed source the text rule remains conservative.
                self.assertEqual(rules(expression, "tools/probe.py"), ["serial-field"])

    def test_real_values_and_undeclared_opaque_names_are_still_found(self):
        for assignment in (f'serial = "{self.VALUE}"', f"serial = '{self.VALUE}'",
                           f"serial = {self.VALUE}", f"serial = {self.VALUE} + record()",
                           f'serial = "{self.VALUE}" + record()',
                           "ser" + f'ial = MANIFESTS + "{self.VALUE}"',
                           "ser" + f"ial = MANIFESTS + b'{self.VALUE}'",
                           "ser" + f"ial = MANIFESTS + f'{self.VALUE}'",
                           f'ID_SERIAL = "{self.VALUE}"', f"serial_number = {self.VALUE}"):
            with self.subTest(assignment=assignment):
                self.assertEqual(self.source_rules(assignment), ["serial-field"])
        self.assertEqual(self.source_rules("ser" + "ial = MANIFESTS"), ["serial-field"])

    def test_nested_rhs_literals_keep_the_serial_finding(self):
        marker = repr(b"NET:STATUS:END\n")
        scalar = repr(self.VALUE.encode())
        for expression in (f"wrap({self.VALUE!r})", f"wrap({scalar})", "wrap(12345678)",
                           f"wrap(f'{self.VALUE}')", "wrap(f'{record()}')", f"wrap([{scalar}])",
                           f"wrap(({scalar},))", f"wrap({{'entry': {scalar}}})",
                           f"outer(inner({scalar}))", f"record(value={scalar})", f"{self.VALUE!r}.encode()",
                           f"record({scalar})[:-len({marker})]",
                           f"record()[:-len({marker})] + wrap({marker})"):
            with self.subTest(expression=expression):
                self.assertEqual(self.source_rules("ser" + "ial = MANIFESTS + " + expression), ["serial-field"])

    def test_status_marker_exemption_requires_the_exact_slice_context(self):
        marker = repr(b"NET:STATUS:END\n")
        for expression in (f"record({marker})", f"len({marker})", f"record()[-len({marker}):]",
                           f"record()[:len({marker})]", f"record()[::len({marker})]",
                           f"record()[0:-len({marker})]", f"record()[:-len({marker}):1]",
                           f"record()[:-helpers.len({marker})]", f"record()[:-size({marker})]",
                           f"record()[:-len({marker}, extra)]", f"record()[:-len({marker}, mode=flag)]",
                           f"record()[:-len(data={marker})]", "record()[:-len('NET:STATUS:END\\n')]",
                           "record()[:-len(b'NET:STATUS:END')]", "record()[:-len(b'NET:STATUS:END\\nextra')]"):
            with self.subTest(expression=expression):
                self.assertEqual(self.source_rules("ser" + "ial = MANIFESTS + " + expression), ["serial-field"])

    def test_module_initializers_must_be_fixed_marker_buffers(self):
        for value in (self.VALUE, self.VALUE.encode(), self.VALUE + "\n", self.VALUE + " suffix\n",
                      b"OPAQUE:CONTENT\n", b"NET:STATUS:BEGIN\n", b"NET:MANIFEST:PASS:PAYLOAD\n",
                      b"NET:MANIFEST:PASS\n" + self.VALUE.encode() + b"\n"):
            with self.subTest(value=value):
                prelude = f"MANIFESTS = {value!r}\n"
                self.assertEqual(self.source_rules(self.EXPRESSION, prelude=prelude), ["serial-field"])
        for initializer in ("unknown_buffer", "read_buffer()", "f'NET:MANIFEST:PASS\\n'", "b''"):
            with self.subTest(initializer=initializer):
                prelude = f"MANIFESTS = {initializer}\n"
                self.assertEqual(self.source_rules(self.EXPRESSION, prelude=prelude), ["serial-field"])
        labelled = "BOARD_" + "SERIAL:" + "ABC" + "DEF" + "\n"
        self.assertEqual(self.source_rules(self.EXPRESSION, prelude=f"MANIFESTS = {labelled!r}\n"),
                         ["serial-field", "serial-field"])

    def test_any_other_binding_withdraws_the_constant_name_exemption(self):
        expression = self.EXPRESSION
        scalar = repr(self.VALUE.encode())
        for body in (f"def check():\n    MANIFESTS = {scalar}\n    {expression}\n",
                     f"def check(MANIFESTS):\n    {expression}\n",
                     f"def check(*, MANIFESTS):\n    {expression}\n",
                     f"class Device:\n    MANIFESTS = {scalar}\n    {expression}\n",
                     expression + f"\nMANIFESTS = {scalar}\n",
                     expression + "\nMANIFESTS = b'NET:MANIFEST:PASS\\n'\n",
                     expression + "\ndel MANIFESTS\n",
                     f"(MANIFESTS := {scalar})\n" + expression,
                     "import device as MANIFESTS\n" + expression,
                     "from device import MANIFESTS\n" + expression,
                     "from device import *\n" + expression,
                     "def MANIFESTS():\n    pass\n" + expression,
                     "class MANIFESTS:\n    pass\n" + expression,
                     "try:\n    pass\nexcept Exception as MANIFESTS:\n    " + expression,
                     "for MANIFESTS in buffers:\n    " + expression,
                     "with read_buffer() as MANIFESTS:\n    " + expression,
                     "match buffer:\n    case MANIFESTS:\n        " + expression,
                     "match buffer:\n    case [*MANIFESTS]:\n        " + expression,
                     "match buffer:\n    case {'kind': _, **MANIFESTS}:\n        " + expression,
                     "def check():\n    global MANIFESTS\n    " + expression,
                     "def outer():\n    MANIFESTS = b''\n    def check():\n"
                     "        nonlocal MANIFESTS\n        " + expression):
            with self.subTest(body=body):
                self.assertEqual(self.source_rules(body), ["serial-field"])

    def test_namespace_references_and_aliases_disable_the_exemption(self):
        for reference in ("globals", "locals", "vars", "exec", "eval", "compile", "getattr", "setattr",
                          "delattr", "__import__", "__builtins__", "builtins", "object.__getattribute__",
                          "object.__setattr__", "object.__delattr__", "record.__globals__", "module.__dict__",
                          "frame.f_globals", "frame.f_locals", "frame.f_builtins", "sys.modules",
                          "sys._getframe", "sys._current_frames", "inspect.currentframe", "inspect.stack",
                          "inspect.getouterframes", "inspect.getinnerframes", "inspect.getmodule",
                          "inspect.getattr_static", "inspect.getmembers", "operator.attrgetter",
                          "operator.methodcaller", "importlib.import_module", "generator.gi_frame"):
            for operation in (f"alias = {reference}\n", f"accept({reference})\n"):
                with self.subTest(operation=operation):
                    self.assertEqual(self.source_rules(operation + self.EXPRESSION), ["serial-field"])
        for imported in ("from helpers import globals as namespace",
                         "from builtins import exec as execute", "import builtins as runtime",
                         "from sys import modules as registry", "from sys import _getframe as frame",
                         "from inspect import currentframe as frame",
                         "from operator import attrgetter as field",
                         "from importlib import import_module as load"):
            with self.subTest(imported=imported):
                self.assertEqual(self.source_rules(imported + "\n" + self.EXPRESSION), ["serial-field"])

    def test_dynamic_namespace_writes_before_or_after_use_keep_the_text_finding(self):
        scalar = repr(self.VALUE.encode())
        for write in (f"globals()['MANIFESTS'] = {scalar}",
                      f"globals().update(MANIFESTS={scalar})",
                      f"namespace = globals\nnamespace()['MANIFESTS'] = {scalar}",
                      f"namespace = locals()\nnamespace['MANIFESTS'] = {scalar}",
                      f"setattr(module, 'MANIFESTS', {scalar})",
                      f"namespace = getattr(module, '__' + 'dict__')\nnamespace['MANIFESTS'] = {scalar}",
                      "execute = exec\nexecute('MANIFESTS = bytes()')",
                      f"sys.modules[__name__].MANIFESTS = {scalar}",
                      f"inspect.currentframe().f_globals['MANIFESTS'] = {scalar}",
                      f"record.__globals__['MANIFESTS'] = {scalar}"):
            for body in (write + "\n" + self.EXPRESSION, self.EXPRESSION + "\n" + write):
                with self.subTest(body=body):
                    self.assertEqual(self.source_rules(body), ["serial-field"])

    def test_namespace_words_in_comments_or_strings_do_not_disable_static_code(self):
        for suffix in ("  # globals exec __dict__", "; note = 'globals exec __dict__'"):
            with self.subTest(suffix=suffix):
                self.assertEqual(self.source_rules(self.EXPRESSION + suffix), [])

    def test_comments_strings_and_docstrings_never_gain_code_exemptions(self):
        for body in ("# " + self.EXPRESSION, repr(self.EXPRESSION),
                     '"""\n' + self.EXPRESSION + '\n"""',
                     "def check():\n    '''\n    " + self.EXPRESSION + "\n    '''\n"):
            with self.subTest(body=body):
                self.assertEqual(self.source_rules(body), ["serial-field"])

    def test_only_the_exact_name_match_is_exempted(self):
        for suffix in (f'; serial_number = "{self.VALUE}"', f'  # serial: {self.VALUE}',
                       f'; detail = "serial: {self.VALUE}"'):
            with self.subTest(suffix=suffix):
                self.assertEqual(self.source_rules(self.EXPRESSION + suffix), ["serial-field"])
        self.assertEqual(self.source_rules(self.EXPRESSION + f'; path = "{HOME}"; key = "{KEY}"'),
                         ["home-path", "key-material"])
        data = (self.PRELUDE + self.EXPRESSION + "  # zz-synthetic-host").encode()
        line = scan._text(data)[-1]
        names = scan.python_serial_names("tools/probe.py", data)
        self.assertEqual(scan.scan_line("tools/probe.py", line, [], ["zz-synthetic-host"], names[3]),
                         ["local-denylist"])

    def test_unicode_prefixes_use_character_spans_and_leave_later_findings_intact(self):
        prefixed = "\u00e9 = '\u03bb'; " + self.EXPRESSION
        self.assertEqual(self.source_rules(prefixed), [])
        self.assertEqual(self.source_rules(prefixed + f'; serial_number = "{self.VALUE}"'), ["serial-field"])

    def test_non_python_or_unparseable_sources_keep_the_text_scan(self):
        self.assertEqual(self.source_rules(self.EXPRESSION, path="docs/probe.md"), ["serial-field"])
        for body in (self.EXPRESSION + "\ninvalid(", self.EXPRESSION + "\n\x00",
                     self.EXPRESSION.encode() + b"\n\xff", self.EXPRESSION + "\n# separator\u2028text"):
            with self.subTest(body=body):
                self.assertEqual(self.source_rules(body), ["serial-field"])


class PatternGaps(unittest.TestCase):
    def test_variants_found_by_the_D2_review(self):
        user = "Zq" + "synth"
        cases = {
            "home-path": ["/home/" + user + "/x", "/var/home/" + user.lower() + "/x",
                          "\\/home\\/" + user.lower(), "%2Fhome%2F" + user.lower()],
            "windows-user-path": ["/mnt/c/Users/" + user, "/c/Users/" + user],
            "mac-address": [".".join(["081b", "2c3d", "4e5f"])],
            "private-ip": [".".join(["100", "64", "1", "9"]), "fd" + "12:3456::1", "fe" + "80::1",
                           ".".join(["010", "000", "000", "001"])],
            "serial-field": ["ID_" + "SERIAL_SHORT=" + "AB12CD34EF"],
            "key-material": ["-----BEGIN PGP " + "PRIVATE KEY BLOCK-----", "PuTTY-User-" + "Key-File-3: ssh-ed25519",
                             "Private" + "Key = " + "A" * 43 + "="],
        }
        for rule, texts in cases.items():
            for text in texts:
                with self.subTest(rule=rule, text=text):
                    self.assertIn(rule, rules(text))

    def test_variants_found_by_the_delta_D2_review(self):
        user = "zq" + "synth"
        hexes = "08" + "1b2c3d4e5f"
        cases = {
            "home-path": ["/mnt/backup" + "/home/" + user + "/x", "/run/host" + "/home/" + user, "../" + "home/" + user,
                          "home/" + user + "/.bashrc", "/" + "HOME/" + user, "cd /" + "Home/" + user, "docs/" + "home/" + user + "/n.txt", "//" + "home//" + user],
            "macos-user-path": ["/Volumes/Data" + "/Users/" + user, "x/" + "Users/" + user + "/n.txt",
                                "cd " + "/users/" + user, "\\/Users\\/" + user, "%2F" + "Users%2F" + user],
            "mac-address": ["mac:" + ":".join(["08", "1b", "2c", "3d", "4e", "5f"]), "hw=" + hexes, "enx" + hexes],
            "serial-field": ['ATTRS{' + 'serial}=="' + "AB12CD34EF" + '"', "i" + "Serial    3 " + "AB12CD34EF"],
        }
        for rule, texts in cases.items():
            for text in texts:
                with self.subTest(rule=rule, text=text):
                    self.assertIn(rule, rules(text))

    def test_variants_found_by_the_second_delta_D2_review(self):
        hexes = "08" + "1b2c3d4e5f"
        cases = {
            "private-ip": ["The NAS is at " + ".".join(["192", "168", "1", "20"]) + "."],
            "mac-address": ["wlx" + hexes, "wwx" + hexes],
            "serial-field": ['ENV{ID_' + 'SERIAL_SHORT}=="' + "WD-WCC6Y1234567" + '"',
                             'ENV{ID_' + 'SERIAL}=="' + "WDC_WD10EZEX-00B_WD-WCC6Y1234567" + '"',
                             'ATTRS{' + 'serial}=="' + "AB12_CD34EF" + '"',
                             "E: ID_" + "SERIAL=" + "WDC_WD10EZEX-08WN4A0_WD-WCC6Y0123456", "E: ID_" + "SERIAL=" + "WD_WX12345678",
                             "ser" + "ial: " + "AB_CDEF123456", "ser" + "ial = " + "1A.2B3C4D5E6F"],
            "home-path": ["/" + "home/" + "\u00e9" + "ric/x"],
            "windows-user-path": ["C:" + "\\" + "Users" + "\\" + "\u00c9" + "lodie"],
        }
        for rule, texts in cases.items():
            for text in texts:
                with self.subTest(rule=rule, text=text):
                    self.assertIn(rule, rules(text))

    def test_prose_and_code_that_resemble_the_new_patterns_pass(self):
        for text in ("Home/End and Shift selection", "Left/Right/Home/End keys", "Windows 11 Home/Pro", "$HOME/projects", "XDG_CONFIG_HOME/x",
                     "build/memory-ci/*/users/memory/report.json", "require(serial == report)", "serial::inject()",
                     "commit " + "a483e7" + "112233"):
            with self.subTest(text=text):
                self.assertEqual(rules(text), [])
        # An IPv6 address with two-digit groups is an address, not a MAC.
        self.assertNotIn("mac-address", rules("fe80::" + ":".join(["aa", "bb", "cc", "dd", "ee", "ff"])))

    def test_public_and_documentation_addresses_pass(self):
        for text in (".".join(["8", "8", "8", "8"]), ".".join(["192", "0", "2", "1"]), "version 10.0.2"):
            with self.subTest(text=text):
                self.assertNotIn("private-ip", rules(text))


class Allowlist(unittest.TestCase):
    ENTRY = {"rule": "private-ip", "paths": ["tools/run_network_*.py"], "cidr": ".".join(["10", "203", "0", "0"]) + "/30",
             "reason": "Synthetic network namespace for the test."}

    def test_entry_is_scoped_by_path_and_cidr(self):
        self.assertEqual(rules(f"ip {PRIVATE}", "tools/run_network_dhcp.py", [self.ENTRY]), [])
        self.assertEqual(rules(f"ip {PRIVATE}", "docs/notes.md", [self.ENTRY]), ["private-ip"])
        other = ".".join(["10", "203", "0", "9"])
        self.assertEqual(rules(f"ip {other}", "tools/run_network_dhcp.py", [self.ENTRY]), ["private-ip"])

    def test_entries_need_a_reason_and_a_known_rule(self):
        for bad in ('[[allow]]\nrule = "home-path"\npaths = ["*"]\nreason = "r"\n',
                    '[[allow]]\nrule = "home-path"\npaths = "docs/x.md"\nreason = "r"\n',
                    '[[allow]]\nrule = "home-path"\npaths = ["docs/**"]\nreason = "r"\n',
                    '[[allow]]\nrule = "home-path"\npaths = ["docs/x.md"]\ncidr = "' + ".".join(["10", "0", "0", "0"]) + '/30"\nreason = "r"\n',
                    '[[allow]]\nrule = "private-ip"\npaths = ["docs/x.md"]\ncidr = "' + ".".join(["10", "0", "0", "0"]) + '/16"\nreason = "r"\n','[[allow]]\nrule = "private-ip"\npaths = ["x"]\ncidr = "' + ".".join(["10", "0", "0", "0"]) + '/8"\n',
                    '[[allow]]\nrule = "nope"\npaths = ["x"]\nreason = "r"\n',
                    '[[allow]]\nrule = "private-ip"\npaths = ["x"]\nreason = "r"\n',
                    '[[allow]]\nrule = "home-path"\npaths = ["x"]\nreason = "r"\nvalue = "v"\n',
                    '[[allow]]\nrule = "home-path"\npaths = ["?*/*"]\nreason = "r"\n',
                    '[[allow]]\nrule = "home-path"\npaths = ["docs/[a-z]*"]\nreason = "r"\n',
                    'cidr = "' + ".".join(["10", "0", "0", "0"]) + '/30"\n'):
            with self.subTest(bad=bad), tempfile.TemporaryDirectory() as tmp:
                (Path(tmp) / ".github").mkdir()
                (Path(tmp) / scan.ALLOWLIST).write_text(bad, encoding="utf-8")
                with self.assertRaises(ValueError):
                    scan.load_allowlist(Path(tmp))

    def test_a_glob_star_stays_inside_one_segment(self):
        entry = {"rule": "home-path", "paths": ["docs/*"], "reason": "r"}
        self.assertEqual(rules(f"{HOME}/x", "docs/a.md", [entry]), [])
        self.assertEqual(rules(f"{HOME}/x", "docs/deep/a.md", [entry]), ["home-path"])

    def test_allowlist_file_may_name_cidrs_but_nothing_else(self):
        self.assertEqual(rules(f'cidr = "{PRIVATE}/32"', scan.ALLOWLIST), [])
        self.assertEqual(rules(f"reason = \"seen at {HOME}\"", scan.ALLOWLIST), ["home-path"])
        self.assertEqual(rules(f"reason = \"seen at {PRIVATE}\"", scan.ALLOWLIST), ["private-ip"])
        self.assertEqual(rules(f"# {PRIVATE}", scan.ALLOWLIST), ["private-ip"])
        self.assertEqual(rules(f'cidr = "{PRIVATE}/32"  # also {PRIVATE}', scan.ALLOWLIST), ["private-ip"])

    def test_repository_allowlist_loads(self):
        self.assertTrue(all(entry["reason"] for entry in scan.load_allowlist(scan.ROOT)))


class Denylist(unittest.TestCase):
    def test_local_denylist_outside_the_repository(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "deny.txt"
            path.write_text("# comment\n  # zz-indented-comment\nzz-synthetic-host\n", encoding="utf-8")
            with mock.patch.dict(os.environ, {"PRIVACY_SCAN_DENYLIST": str(path)}):
                denylist = scan.load_denylist()
        self.assertEqual(rules("ping ZZ-Synthetic-Host.local", denylist=denylist), ["local-denylist"])
        self.assertEqual(rules("x # zz-indented-comment", denylist=denylist), [])

    def test_denylist_inside_the_repository_is_refused(self):
        with mock.patch.dict(os.environ, {"PRIVACY_SCAN_DENYLIST": str(scan.ROOT / "README.md")}):
            with self.assertRaises(ValueError):
                scan.load_denylist()


class Diff(unittest.TestCase):
    def git(self, *args):
        subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@example.invalid", *args],
                       cwd=self.repo, check=True, capture_output=True)

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.repo = Path(self.tmp.name)
        self.git("init", "-q")
        (self.repo / "a.txt").write_text(f"keep\nold {HOME}\n", encoding="utf-8")
        self.git("add", "a.txt")
        self.git("commit", "-q", "-m", "base")

    def tearDown(self):
        self.tmp.cleanup()

    def test_only_added_lines_with_their_numbers(self):
        (self.repo / "a.txt").write_text(f"keep\nnew {MAC}\n", encoding="utf-8")
        (self.repo / "b.txt").write_text("one\ntwo\n", encoding="utf-8")
        self.git("add", "-A")
        self.git("commit", "-q", "-m", "change")
        lines = scan.added_lines("HEAD~1", "HEAD", self.repo)
        self.assertEqual(lines, [("a.txt", 0, "a.txt"), ("a.txt", 2, f"new {MAC}"), ("b.txt", 0, "b.txt"),
                                 ("b.txt", 1, "one"), ("b.txt", 2, "two")])

    def test_a_large_repetitive_change_is_scanned_in_full_between_its_unchanged_ends(self):
        def write(middle):
            (self.repo / "a.txt").write_text("\n".join(["first", *middle, "last"]) + "\n", encoding="utf-8")
            self.git("commit", "-q", "-am", "generated")
        write(["old", *["0,"] * 1100, "old"])
        changed = [f"new {MAC}", *["0,"] * 1100, "new"]
        write(changed)
        self.assertEqual(scan.added_lines("HEAD~1", "HEAD", self.repo),
                         [("a.txt", 0, "a.txt"), *(("a.txt", n, text) for n, text in enumerate(changed, 2))])
        write([f"new {MAC}", *["0,"] * 1100, "again"])
        self.assertEqual(scan.added_lines("HEAD~1", "HEAD", self.repo), [("a.txt", 0, "a.txt"), ("a.txt", 1103, "again")])

    def test_a_large_change_that_only_takes_lines_away_adds_none(self):
        def write(lines):
            (self.repo / "a.txt").write_text("\n".join(lines) + "\n", encoding="utf-8")
            self.git("commit", "-q", "-am", "generated")
        kept = [*["0,"] * 600, f"kept {MAC}", *["0,"] * 600]
        write(["gone", *kept, "gone", "last"])
        write([*kept, "last"])
        self.assertEqual(scan.added_lines("HEAD~1", "HEAD", self.repo), [("a.txt", 0, "a.txt")])
        # The same lines in another order are not a removal, so everything between the unchanged ends counts.
        write([f"kept {MAC}", *["0,"] * 1200, "last"])
        self.assertIn(("a.txt", 1, f"kept {MAC}"), scan.added_lines("HEAD~1", "HEAD", self.repo))

    def test_a_moved_file_is_scanned_in_full(self):
        (self.repo / "evidence").mkdir()
        self.git("mv", "a.txt", "evidence/a.txt")
        self.git("commit", "-q", "-m", "move")
        lines = scan.added_lines("HEAD~1", "HEAD", self.repo)
        self.assertEqual(lines, [("evidence/a.txt", 0, "evidence/a.txt"), ("evidence/a.txt", 1, "keep"),
                                 ("evidence/a.txt", 2, f"old {HOME}")])
        self.assertEqual(scan.scan_line(*lines[2][::2], [], []), ["home-path"])

    def test_diff_text_cannot_forge_a_header(self):
        (self.repo / "a.txt").write_text("keep\n++ /dev/null\n" + f"later {HOME}\n", encoding="utf-8")
        self.git("commit", "-q", "-am", "forge")
        texts = [text for _, _, text in scan.added_lines("HEAD~1", "HEAD", self.repo)]
        self.assertIn(f"later {HOME}", texts)

    def test_binary_and_utf16_content_is_searched(self):
        (self.repo / "c.bin").write_bytes(b"\x00\x01" + HOME.encode())
        (self.repo / "d.txt").write_bytes(("x " + HOME).encode("utf-16"))
        self.git("add", "-A")
        self.git("commit", "-q", "-m", "binary")
        found = [r for path, _, text in scan.added_lines("HEAD~1", "HEAD", self.repo)
                 for r in scan.scan_line(path, text, [], [])]
        self.assertEqual(found.count("home-path"), 2)

    def test_a_personal_value_in_a_path_is_found(self):
        name = "nic-" + "-".join(["08", "1b", "2c", "3d", "4e", "5f"]) + ".txt"
        (self.repo / name).write_text("x\n", encoding="utf-8")
        self.git("add", "-A")
        self.git("commit", "-q", "-m", "path")
        found = [r for path, _, text in scan.added_lines("HEAD~1", "HEAD", self.repo)
                 for r in scan.scan_line(path, text, [], [])]
        self.assertIn("mac-address", found)

    def run_main(self):
        out = io.StringIO()
        with mock.patch.object(scan, "ROOT", self.repo), contextlib.redirect_stdout(out), \
                contextlib.redirect_stderr(io.StringIO()):
            code = scan.main(["--base", "HEAD~1", "--head", "HEAD"])
        return code, out.getvalue()

    def test_source_prefilter_skips_non_candidates_without_skipping_findings(self):
        value = PythonSerialExpressions.VALUE
        for path, content in (("clean.py", "answer = 42\n"), (f"serial={value}.py", "answer = 42\n"),
                              ("notes.md", SERIAL + "\n"), ("network.py", f"host = {PRIVATE!r}\n")):
            (self.repo / path).write_text(content, encoding="utf-8")
        self.git("add", "-A")
        self.git("commit", "-q", "-m", "no Python serial candidate in content")
        with mock.patch.object(scan, "python_serial_names", side_effect=AssertionError("unexpected parse")):
            code, output = self.run_main()
        self.assertEqual(code, 1)
        self.assertIn("notes.md:1: serial-field", output)
        self.assertIn("network.py:1: private-ip", output)
        self.assertIn("<path withheld: it contains a finding>:0: serial-field", output)
        self.assertNotIn(value, output)

    def test_source_prefilter_ignores_unchanged_serial_candidates(self):
        path = self.repo / "probe.py"
        original = PythonSerialExpressions.PRELUDE + PythonSerialExpressions.EXPRESSION + "\n"
        path.write_text(original, encoding="utf-8")
        self.git("add", "probe.py")
        self.git("commit", "-q", "-m", "existing console buffer")
        path.write_text(original + "# an ordinary new comment\n", encoding="utf-8")
        self.git("commit", "-q", "-am", "no added serial candidate")
        with mock.patch.object(scan, "python_serial_names", side_effect=AssertionError("unexpected parse")):
            self.assertEqual(self.run_main()[0], 0)

    def test_source_prefilter_parses_the_full_selected_commit_blob(self):
        path = self.repo / "probe.py"
        original = PythonSerialExpressions.PRELUDE + "namespace = globals()\n"
        path.write_text(original, encoding="utf-8")
        self.git("add", "probe.py")
        self.git("commit", "-q", "-m", "existing dynamic namespace access")
        changed = original + PythonSerialExpressions.EXPRESSION + "\n"
        path.write_text(changed, encoding="utf-8")
        (self.repo / "unrelated.py").write_text("answer = 42\n", encoding="utf-8")
        self.git("add", "-A")
        self.git("commit", "-q", "-m", "add one candidate")
        with mock.patch.object(scan, "python_serial_names", wraps=scan.python_serial_names) as parse:
            code, output = self.run_main()
        parse.assert_called_once_with("probe.py", changed.encode())
        self.assertEqual(code, 1)
        self.assertIn("probe.py:4: serial-field", output)

    def test_python_source_context_applies_to_diff_and_every_historical_commit(self):
        path = self.repo / "probe.py"
        original = PythonSerialExpressions.PRELUDE + PythonSerialExpressions.EXPRESSION + "\n"
        path.write_text(original, encoding="utf-8")
        self.git("add", "probe.py")
        self.git("commit", "-q", "-m", "console buffer")
        self.assertEqual(self.run_main()[0], 0)
        path.write_text(original + '"""\n' + SERIAL + '\n"""\n', encoding="utf-8")
        self.git("commit", "-q", "-am", "serial data in docstring")
        path.write_text(original, encoding="utf-8")
        self.git("commit", "-q", "-am", "remove serial data")
        output = io.StringIO()
        with mock.patch.object(scan, "ROOT", self.repo), contextlib.redirect_stdout(output), \
                contextlib.redirect_stderr(io.StringIO()):
            code = scan.main(["--each-commit", "--base", "HEAD~3", "--head", "HEAD"])
        self.assertEqual(code, 1)
        self.assertIn("probe.py:5: serial-field", output.getvalue())
        self.assertNotIn("probe.py:3: serial-field", output.getvalue())
        self.assertNotIn(SERIAL, output.getvalue())

    def test_a_path_holding_a_value_is_withheld_from_the_report(self):
        mac = "-".join(["08", "1b", "2c", "3d", "4e", "5f"])
        (self.repo / f"nic-{mac}.txt").write_text("x\n", encoding="utf-8")
        (self.repo / "plain.txt").write_text(f"{HOME}/x\n", encoding="utf-8")
        self.git("add", "-A")
        self.git("commit", "-q", "-m", "path")
        code, out = self.run_main()
        self.assertEqual(code, 1)
        self.assertNotIn(mac, out)
        self.assertIn("<path withheld: it contains a finding>:0: mac-address", out)
        self.assertIn("plain.txt:1: home-path", out)

    def test_a_malformed_proposed_allowlist_fails_before_it_lands(self):
        (self.repo / ".github").mkdir()
        (self.repo / scan.ALLOWLIST).write_text('[[allow]]\nrule = "nope"\npaths = ["x"]\nreason = "r"\n',
                                                 encoding="utf-8")
        self.git("add", "-A")
        self.git("commit", "-q", "-m", "bad allowlist")
        self.assertEqual(self.run_main()[0], 1)

    def test_an_invalid_proposed_allowlist_never_prints_its_values(self):
        (self.repo / ".github").mkdir()
        host = ".".join(["10", "203", "0", "23"])
        base = subprocess.run(["git", "rev-parse", "HEAD"], cwd=self.repo, check=True, capture_output=True,
                              text=True).stdout.strip()
        for bad in (f'[[allow]]\nrule = "private-ip"\npaths = ["x"]\ncidr = "{host}/24"\nreason = "r"\n',
                    f'[[allow]]\nrule = "{host}"\npaths = ["x"]\nreason = "r"\n',
                    f'[other]\ncidr = "{host}/32"\n'):
            with self.subTest(bad=bad):
                (self.repo / scan.ALLOWLIST).write_text(bad, encoding="utf-8")
                self.git("add", "-A")
                self.git("commit", "-q", "-m", "bad allowlist")
                out, err = io.StringIO(), io.StringIO()
                with mock.patch.object(scan, "ROOT", self.repo), contextlib.redirect_stdout(out), \
                        contextlib.redirect_stderr(err):
                    code = scan.main(["--base", base, "--head", "HEAD"])
                self.assertEqual(code, 1)
                self.assertNotIn(host, out.getvalue() + err.getvalue())

    def test_a_file_turned_into_a_symlink_is_scanned(self):
        (self.repo / "a.txt").unlink()
        os.symlink(HOME + "/secret", self.repo / "a.txt")
        self.git("add", "-A")
        self.git("commit", "-q", "-m", "type change")
        found = [r for path, _, text in scan.added_lines("HEAD~1", "HEAD", self.repo)
                 for r in scan.scan_line(path, text, [], [])]
        self.assertIn("home-path", found)

    def test_a_submodule_gitlink_is_scanned_by_path_only(self):
        commit = subprocess.run(["git", "rev-parse", "HEAD"], cwd=self.repo, check=True, capture_output=True,
                                text=True).stdout.strip()
        self.git("update-index", "--add", "--cacheinfo", f"160000,{commit},vendor/mod")
        self.git("commit", "-q", "-m", "submodule")
        self.assertEqual(scan.added_lines("HEAD~1", "HEAD", self.repo), [("vendor/mod", 0, "vendor/mod")])

    def test_the_allowlist_comes_from_the_base(self):
        """A change cannot widen the allowlist and use the new entry in the same diff."""
        (self.repo / ".github").mkdir()
        (self.repo / scan.ALLOWLIST).write_text(
            '[[allow]]\nrule = "home-path"\npaths = ["a.txt"]\nreason = "r"\n', encoding="utf-8")
        (self.repo / "a.txt").write_text(f"keep\nnew {HOME}/x\n", encoding="utf-8")
        self.git("add", "-A")
        self.git("commit", "-q", "-m", "widen and use")
        self.assertEqual(scan.load_allowlist(self.repo, "HEAD~1"), [])
        self.assertEqual(len(scan.load_allowlist(self.repo, "HEAD")), 1)
        with self.assertRaises(subprocess.CalledProcessError):
            scan.load_allowlist(self.repo, "no-such-commit")
        with mock.patch.object(scan, "ROOT", self.repo), contextlib.redirect_stdout(io.StringIO()), \
                contextlib.redirect_stderr(io.StringIO()):
            self.assertEqual(scan.main(["--base", "HEAD~1", "--head", "HEAD"]), 1)

    def test_output_names_location_and_rule_but_never_the_value(self):
        (self.repo / "a.txt").write_text(f"keep\nnew {MAC}\n", encoding="utf-8")
        self.git("commit", "-q", "-am", "change")
        out, err = io.StringIO(), io.StringIO()
        with mock.patch.object(scan, "ROOT", self.repo), contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = scan.main(["--base", "HEAD~1", "--head", "HEAD"])
        self.assertEqual(code, 1)
        self.assertIn("a.txt:2: mac-address", out.getvalue())
        self.assertNotIn(MAC, out.getvalue() + err.getvalue())


def generated_keys() -> list[bytes]:
    if x509 is None:
        return [DER_PKCS8]
    der, pkcs8, sec1 = serialization.Encoding.DER, serialization.PrivateFormat.PKCS8, \
        serialization.PrivateFormat.TraditionalOpenSSL
    none = serialization.NoEncryption()
    ec_key, rsa_key = ec.generate_private_key(ec.SECP256R1()), rsa.generate_private_key(65537, 2048)
    return [DER_PKCS8, ed25519.Ed25519PrivateKey.generate().private_bytes(der, pkcs8, none),
            ec_key.private_bytes(der, pkcs8, none), ec_key.private_bytes(der, sec1, none),
            rsa_key.private_bytes(der, pkcs8, none), rsa_key.private_bytes(der, sec1, none)]


def tracked_file_findings(root: Path, entries: list[dict]) -> list[tuple[str, list[str]]]:
    """File rules (key files, DER keys, build output by name or magic) over every tracked blob."""
    paths = subprocess.run(["git", "ls-files", "-z", "-s"], cwd=root, check=True,
                           capture_output=True).stdout.decode().split("\0")[:-1]
    # Symlink targets and submodule gitlinks have no file content.
    files = [(meta.split()[1], path) for meta, path in (entry.split("\t", 1) for entry in paths)
             if meta.split()[0] not in ("120000", "160000")]
    out = subprocess.run(["git", "cat-file", "--batch"], cwd=root, check=True, capture_output=True,
                         input="".join(f"{blob}\n" for blob, _ in files).encode()).stdout
    found, at = [], 0
    for _, path in files:
        header_end = out.index(b"\n", at)
        size = int(out[at:header_end].split()[2])
        data, at = out[header_end + 1:header_end + 1 + size], header_end + 2 + size
        rules = scan.file_findings(path, data, True, entries)
        if rules:
            found.append((path, rules))
    return found


class TrackedFiles(unittest.TestCase):
    def test_no_tracked_key_file_or_build_output(self):
        entries = scan.load_allowlist(scan.ROOT, "HEAD")
        self.assertEqual([path for path, _ in tracked_file_findings(scan.ROOT, entries)], [])

    def test_the_check_finds_synthetic_tracked_offenders(self):
        with tempfile.TemporaryDirectory() as tmp:
            run = lambda *a, data=None: subprocess.run(["git", *a], cwd=tmp, input=data, check=True,
                                                       capture_output=True).stdout.decode().strip()
            run("init", "-q")
            bad = {"a/k.pem": b"x", "b/lib.rlib": b"x", "c/blob.bin": DER_PKCS8, "d/tool": ELF_OBJECT}
            for path, data in {**bad, "src/lib.rs": b"fn main() {}\n", "docs/mac.md": b"aa:bb:cc:dd:ee:ff\n"}.items():
                blob = run("hash-object", "-w", "--stdin", data=data)
                run("update-index", "--add", "--cacheinfo", f"100644,{blob},{path}")
            self.assertEqual(sorted(path for path, _ in tracked_file_findings(Path(tmp), [])), sorted(bad))


class FileRules(unittest.TestCase):
    def test_der_private_keys_are_found(self):
        for data in generated_keys():
            with self.subTest(head=data[:8].hex()):
                self.assertTrue(scan.der_private_key(data))
                self.assertEqual(scan.file_findings("fixtures/blob", data, True, []), ["key-material"])

    def test_der_that_is_not_a_private_key_passes(self):
        samples = [b"", b"\x30", b"\x30\x00", DER_PKCS8[:-1], DER_PKCS8 + b"\x00", b"\x30\x03\x02\x01\x00",
                   bytes.fromhex("3006020100020100"),  # two integers: not an RSA key
                   bytes.fromhex("3009020103300404020000"),  # version 3 (a PKCS#12 shape)
                   b"0 = version line\n"]
        if x509 is not None:
            key = ec.generate_private_key(ec.SECP256R1())
            name = x509.Name([x509.NameAttribute(x509.oid.NameOID.COMMON_NAME, "synthetic")])
            import datetime
            now = datetime.datetime(2026, 1, 1, tzinfo=datetime.timezone.utc)
            cert = (x509.CertificateBuilder().subject_name(name).issuer_name(name).public_key(key.public_key())
                    .serial_number(1).not_valid_before(now).not_valid_after(now + datetime.timedelta(days=1))
                    .sign(key, hashes.SHA256()))
            rsa_public = rsa.generate_private_key(65537, 2048).public_key()
            samples += [cert.public_bytes(serialization.Encoding.DER),
                        key.public_key().public_bytes(serialization.Encoding.DER,
                                                      serialization.PublicFormat.SubjectPublicKeyInfo),
                        rsa_public.public_bytes(serialization.Encoding.DER, serialization.PublicFormat.PKCS1)]
        for data in samples:
            with self.subTest(head=data[:8].hex()):
                self.assertFalse(scan.der_private_key(data))

    def test_key_file_names(self):
        for path in ("a/key.der", "a/k.PEM", "id.key", "k.p8", "k.pk8", "c.p12", "c.pfx", ".env", "svc/.env.local"):
            with self.subTest(path=path):
                self.assertIn("key-file", scan.file_findings(path, b"x", True, []))
        for path in ("a/env.md", "a/.environment", "docs/keys.md", "a/key.der.md"):
            with self.subTest(path=path):
                self.assertEqual(scan.file_findings(path, b"x", True, []), [])
        self.assertEqual(scan.file_findings("a/key.der", b"x", False, []), [])  # only new paths
        entry = {"rule": "key-file", "paths": ["tools/update-keys/TEST-*"], "reason": "r"}
        self.assertEqual(scan.file_findings("tools/update-keys/TEST-a.pem", b"x", True, [entry]), [])

    def test_generated_binaries(self):
        pe = b"MZ" + b"\x00" * 58 + (64).to_bytes(4, "little") + b"PE\x00\x00"
        for path, data in (("bin/x", ELF_OBJECT), ("bin/y", pe), ("bin/z", b"\xcf\xfa\xed\xfe" + b"\x00" * 8),
                           ("lib/libx.a", b"!<arch>\n"), ("x.o", b"x"), ("x.rlib", b"x"), ("x.rmeta", b"x"),
                           ("x.so", b"x"), ("svc/target/debug/x.d", b"x: y\n")):
            with self.subTest(path=path):
                self.assertEqual(scan.file_findings(path, data, False, []), ["generated-binary"])
        for path, data in (("docs/a.d", b"x"), ("Main.class", b"\xca\xfe\xba\xbe"), ("README.md", b"MZ text"),
                           ("a/target.d", b"x")):
            with self.subTest(path=path):
                self.assertEqual(scan.file_findings(path, data, False, []), [])

    def test_strings_inside_a_binary_are_still_scanned(self):
        found = [rule for line in scan._text(ELF_OBJECT) for rule in scan.scan_line("x.o", line, [], [])]
        self.assertEqual(found, ["home-path"])

    def test_file_rules_are_valid_allowlist_rules(self):
        with tempfile.TemporaryDirectory() as tmp:
            (Path(tmp) / ".github").mkdir()
            (Path(tmp) / scan.ALLOWLIST).write_text(
                '[[allow]]\nrule = "generated-binary"\npaths = ["fixtures/x.o"]\nreason = "r"\n', encoding="utf-8")
            self.assertEqual(len(scan.load_allowlist(Path(tmp))), 1)


HOOK = scan.ROOT / "tools" / "git-hooks" / "pre-push"


class PrePushHook(unittest.TestCase):
    """The hook in a throwaway clone with a bare remote; global Git configuration is ignored."""

    def run_git(self, *args, cwd=None, check=True):
        env = dict(os.environ, GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1")
        return subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@example.invalid", *args],
                              cwd=cwd or self.repo, check=check, capture_output=True, text=True, env=env)

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        root = Path(self.tmp.name)
        self.remote, self.repo = root / "remote.git", root / "work"
        self.run_git("init", "-q", "--bare", str(self.remote), cwd=root)
        self.run_git("init", "-q", "-b", "main", str(self.repo), cwd=root)
        (self.repo / "tools" / "git-hooks").mkdir(parents=True)
        (self.repo / "tools" / "privacy_diff_scan.py").write_bytes((scan.ROOT / "tools" / "privacy_diff_scan.py").read_bytes())
        hook = self.repo / "tools" / "git-hooks" / "pre-push"
        hook.write_bytes(HOOK.read_bytes())
        hook.chmod(0o755)
        (self.repo / ".git" / "info" / "exclude").write_text("tools/\n", encoding="utf-8")  # the hook, not pushed
        self.run_git("config", "core.hooksPath", "tools/git-hooks")
        self.run_git("remote", "add", "origin", str(self.remote))
        self.commit({"README.md": b"clean\n"})
        self.assertEqual(self.push("main").returncode, 0)

    def tearDown(self):
        self.tmp.cleanup()

    def commit(self, files):
        for name, data in files.items():
            (self.repo / name).parent.mkdir(parents=True, exist_ok=True)
            (self.repo / name).write_bytes(data)
        self.run_git("add", "--", *files)
        self.run_git("commit", "-q", "-m", "change")

    def push(self, ref):
        return self.run_git("push", "origin", ref, check=False)

    def remote_tip(self, ref):
        return self.run_git("rev-parse", "--verify", "--quiet", f"refs/heads/{ref}", cwd=self.remote, check=False).stdout.strip()

    def test_the_incident_is_refused_and_the_remote_is_unchanged(self):
        before = self.remote_tip("main")
        key = generated_keys()[-1] if x509 is not None else DER_PKCS8
        self.commit({"services/net-tls/target/debug/x.o": ELF_OBJECT, "services/net-tls/target/tmp/n03/key.der": key})
        result = self.push("main")
        self.assertNotEqual(result.returncode, 0)
        for rule in ("home-path", "generated-binary", "key-file", "key-material"):
            self.assertIn(rule, result.stderr)
        self.assertNotIn(HOME, result.stderr + result.stdout)
        self.assertEqual(self.remote_tip("main"), before)

    def test_a_clean_commit_pushes(self):
        self.commit({"docs/notes.md": b"an ordinary line\n"})
        result = self.push("main")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.remote_tip("main"), self.run_git("rev-parse", "HEAD").stdout.strip())

    def test_pem_env_and_der_keys_each_give_their_rule(self):
        for name, data, expected in (("certs/a.pem", (KEY + "\n").encode(), {"key-file", "key-material"}),
                                     ("svc/.env", b"TOKEN=placeholder\n", {"key-file"}),
                                     ("blobs/k.bin", DER_PKCS8, {"key-material"})):
            with self.subTest(name=name):
                self.run_git("reset", "-q", "--hard", "origin/main")
                self.commit({name: data})
                result = self.push("main")
                self.assertNotEqual(result.returncode, 0)
                found = {line.rsplit(": ", 1)[-1] for line in result.stderr.splitlines() if ":0: " in line or ":1: " in line}
                self.assertEqual(found, expected)

    def test_a_new_branch_push_scans_every_new_commit(self):
        self.run_git("checkout", "-q", "-b", "topic")
        self.commit({"docs/a.md": f"seen at {HOME}/x\n".encode()})
        self.commit({"docs/b.md": b"clean\n"})
        result = self.push("topic")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("docs/a.md:1: home-path", result.stderr)
        self.assertEqual(self.remote_tip("topic"), "")

    def test_a_value_deleted_by_a_later_commit_is_still_refused(self):
        self.commit({"services/x/target/debug/x.o": ELF_OBJECT, "docs/c.md": f"at {HOME}/y\n".encode()})
        self.run_git("rm", "-q", "--", "services/x/target/debug/x.o", "docs/c.md")
        self.run_git("commit", "-q", "-m", "remove")
        self.commit({"docs/d.md": b"clean\n"})
        before = self.remote_tip("main")
        result = self.push("main")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("docs/c.md:1: home-path", result.stderr)
        self.assertIn("services/x/target/debug/x.o:0: generated-binary", result.stderr)
        self.assertNotIn(HOME, result.stderr + result.stdout)
        self.assertEqual(self.remote_tip("main"), before)

    def test_clean_commits_and_a_merge_of_main_push(self):
        self.run_git("checkout", "-q", "-b", "topic")
        self.commit({"docs/a.md": b"one\n"})
        self.commit({"docs/b.md": b"two\n"})
        self.assertEqual(self.push("topic").returncode, 0)
        self.run_git("checkout", "-q", "main")
        self.commit({"docs/m.md": b"on main\n"})
        self.assertEqual(self.push("main").returncode, 0)
        self.run_git("checkout", "-q", "topic")
        self.run_git("merge", "-q", "--no-edit", "main")
        result = self.push("topic")
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_an_evil_merge_is_refused(self):
        self.run_git("checkout", "-q", "-b", "topic")
        self.commit({"docs/a.md": b"one\n"})
        self.run_git("checkout", "-q", "main")
        self.commit({"docs/m.md": b"on main\n"})
        self.assertEqual(self.push("main").returncode, 0)
        self.run_git("checkout", "-q", "topic")
        self.run_git("merge", "-q", "--no-commit", "main")
        (self.repo / "docs" / "e.md").write_bytes(f"at {HOME}/z\n".encode())
        self.run_git("add", "--", "docs/e.md")
        self.run_git("commit", "-q", "--no-edit")
        result = self.push("topic")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("docs/e.md:1: home-path", result.stderr)

    def test_a_deletion_pushes(self):
        self.run_git("checkout", "-q", "-b", "gone")
        self.assertEqual(self.push("gone").returncode, 0)
        self.assertEqual(self.push(":gone").returncode, 0)
        self.assertEqual(self.remote_tip("gone"), "")


class InstallHooks(unittest.TestCase):
    def test_wrapper_keeps_existing_hooks_and_never_overwrites_a_foreign_pre_push(self):
        import install_git_hooks
        with tempfile.TemporaryDirectory() as tmp, \
                mock.patch.dict(os.environ, {"GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1"}), \
                contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
            repo = Path(tmp)
            subprocess.run(["git", "init", "-q", str(repo)], check=True)
            hooks = repo / ".git" / "hooks"
            (hooks / "post-commit").write_text("#!/bin/sh\n", encoding="utf-8")
            self.assertEqual(install_git_hooks.main(repo), 0)
            self.assertEqual(install_git_hooks.main(repo), 0)  # idempotent
            self.assertIn("tools/git-hooks/pre-push", (hooks / "pre-push").read_text(encoding="utf-8"))
            self.assertTrue((hooks / "post-commit").exists())
            (hooks / "pre-push").write_text("#!/bin/sh\nexit 0\n", encoding="utf-8")
            self.assertEqual(install_git_hooks.main(repo), 1)
            self.assertEqual((hooks / "pre-push").read_text(encoding="utf-8"), "#!/bin/sh\nexit 0\n")


if __name__ == "__main__":
    unittest.main()
