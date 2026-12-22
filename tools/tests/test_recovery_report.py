"""Recovery-time evaluation on synthetic data (#530). Nothing here is a measurement."""
import json
from pathlib import Path
import random
import subprocess
import sys
import tempfile
import unittest

TOOLS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(TOOLS))
import recovery_report as rr
from common import sha256_bytes

S = 1_000_000_000


def case(name="volume-exception", runs=100, **changes):
    return {"case": name, "component": "volume", "injection": "exception", "load": "idle", "runs": runs,
            "expected": "recovered", "limit_s": 5, "storage_check": True} | changes


def plan(*cases, **changes):
    return json.dumps({"format": "recovery-plan", "version": 1, "synthetic": True, "source_commit": "a" * 40,
                       "kernel_sha256": "b" * 64, "image_check_sha256": None, "hardware_class": "vm-kvm", "hardware_label": "synthetic",
                       "seed": 1, "foreign_load_max": 0.1, "cases": list(cases)} | changes).encode()


def run(number, total=1.0, name="volume-exception", **changes):
    times = {p: 7 * S + int(total * S * share) for p, share in
             (("T0", 0), ("T1", .1), ("T2", .2), ("T3", .7), ("T4", 1), ("T5", 1.5))}
    return {"case": name, "run": number, "outcome": "recovered", "times": times, "cause": None, "lost_confirmed": 0,
            "tasks_ok": 3, "tasks_total": 3, "foreign_load": 0.01, "log_sha256": "c" * 64} | changes


def evaluate(plan_raw, runs):
    head = {"format": "recovery-runs", "version": 1, "plan_sha256": sha256_bytes(plan_raw)}
    return rr.evaluate(plan_raw, "\n".join(json.dumps(r) for r in [head, *runs]).encode())


def only(plan_raw, runs):
    return evaluate(plan_raw, runs)["cases"][0]


class Statistics(unittest.TestCase):
    def test_upper_ranks_match_the_published_plan(self):
        self.assertEqual((rr.upper_rank(100, 95), rr.upper_rank(1000, 99)), (99, 996))
        self.assertIsNone(rr.upper_rank(20, 95))

    def test_success_interval(self):
        low, high = rr.success_interval(100, 100)
        self.assertAlmostEqual(low, 0.025 ** (1 / 100), places=9)
        self.assertEqual(high, 1.0)
        low, high = rr.success_interval(5, 10)  # published exact interval: 0.1871 to 0.8129
        self.assertAlmostEqual(low, 0.1871, places=4)
        self.assertAlmostEqual(high, 0.8129, places=4)
        self.assertEqual(rr.success_interval(0, 10)[0], 0.0)

    def test_large_series_does_not_overflow(self):
        self.assertAlmostEqual(rr.binomial_cdf(2500, 5001, 0.5), 0.5, places=6)


class Evaluation(unittest.TestCase):
    def test_known_percentiles_in_any_order(self):
        runs = [run(i, i / 1000) for i in range(1, 1001)]
        random.Random(530).shuffle(runs)
        result = only(plan(case(runs=1000)), runs)
        times = result["limited_time_s"]
        self.assertEqual([times[k] for k in ("p50", "p95", "p99", "max", "p99_upper95")], [.5, .95, .99, 1, .996])
        self.assertEqual(times["mean_of_successful"], 0.5005)
        self.assertEqual(result["phases"]["detection_s"]["p95"], 0.095)
        self.assertEqual((result["status"], result["success_share"], result["exceptions"]), ("p95-within-target", 1, []))

    def test_too_few_runs_give_no_percentile_or_verdict(self):
        result = only(plan(case(runs=99)), [run(i) for i in range(1, 100)])
        self.assertIsNone(result["limited_time_s"]["p95"])
        self.assertEqual(result["status"], "too-few-runs")
        self.assertIsNone(only(plan(case()), [run(i) for i in range(1, 101)])["limited_time_s"]["p99"])

    def test_failed_runs_rank_above_all_times(self):
        def series(failed):
            return [run(i, outcome="stopped", times={"T0": 1}, cause="known-hang") if i <= failed else run(i)
                    for i in range(1, 101)]
        five, six = only(plan(case()), series(5)), only(plan(case()), series(6))
        self.assertEqual((five["limited_time_s"]["p95"], five["limited_time_s"]["max"]), (1, "failed"))
        self.assertEqual(five["success_share"], 0.95)
        self.assertEqual((six["limited_time_s"]["p95"], six["status"]), ("failed", "p95-above-target"))
        self.assertEqual(six["limited_time_s"]["mean_of_successful"], 1)
        self.assertEqual(six["exceptions"][0], {"run": 1, "reason": "outcome-stopped", "cause": "known-hang",
                                                "log_sha256": "c" * 64})

    def test_facts_override_the_reported_outcome(self):
        incomplete = run(1)
        del incomplete["times"]["T3"]
        for bad, reason in ((run(1, 50.1), "timeout"), (incomplete, "missing-t3"),
                            (run(1, lost_confirmed=None), "storage-not-checked"),
                            (run(1, outcome="restarted"), "outcome-restarted")):
            with self.subTest(reason):
                result = only(plan(case()), [bad, *(run(i) for i in range(2, 101))])
                self.assertEqual([e["reason"] for e in result["exceptions"]], [reason])
                self.assertEqual(result["successful"], 99)

    def test_slow_but_recovered_run_is_listed(self):
        result = only(plan(case()), [run(1, 6), *(run(i) for i in range(2, 101))])
        self.assertEqual((result["successful"], result["exceptions"][0]["reason"]), (100, "above-limit"))

    def test_one_lost_save_decides_the_case(self):
        for load in (0.01, 0.5):
            result = evaluate(plan(case()), [run(1, lost_confirmed=1, foreign_load=load),
                                             *(run(i) for i in range(2, 101))])
            self.assertEqual(result["cases"][0]["status"], "lost-confirmed-save")
            self.assertEqual(result["components"]["volume"]["lost_confirmed"], 1)

    def test_foreign_load_invalidates_the_whole_case(self):
        result = only(plan(case()), [run(1, foreign_load=0.11), *(run(i) for i in range(2, 101))])
        self.assertEqual(result["status"], "invalid-foreign-load")
        self.assertNotIn("limited_time_s", result)

    def test_missing_stability_is_visible(self):
        runs = [run(i) for i in range(1, 101)]
        del runs[0]["times"]["T5"]
        result = only(plan(case()), runs)
        self.assertEqual((result["successful"], result["phases"]["stable_s"]["max"]), (100, "failed"))

    def test_restart_limited_and_undisturbed_cases(self):
        raw = plan(case("reset", component="kernel", expected="restarted", limit_s=30),
                   case("loop", 2, expected="limited", limit_s=None),
                   case("quiet", 2, component="none", injection="none", expected="undisturbed", limit_s=None))
        runs = [run(i, 100, "reset", outcome="restarted") for i in range(1, 101)]
        runs += [run(i, name="loop", outcome="limited", times={"T0": 1, "T1": 2}) for i in (1, 2)]
        runs += [run(1, name="quiet", outcome="undisturbed", times={}),
                 run(2, name="quiet", outcome="undisturbed", times={"T1": 5})]
        report = evaluate(raw, runs)
        reset, loop, quiet = report["cases"]
        self.assertEqual((reset["limited_time_s"]["p95"], reset["phases"]["total_s"]["p95"]), (20, 100))
        self.assertEqual((reset["status"], loop["status"]), ("p95-within-target", "as-expected"))
        self.assertEqual((quiet["status"], quiet["exceptions"][0]["reason"]), ("has-failures", "false-detection"))
        self.assertEqual(set(report["components"]), {"kernel", "volume", "none"})

    def test_other_tasks_share(self):
        runs = [run(i, tasks_ok=2 if i <= 50 else 4, tasks_total=4) for i in range(1, 101)]
        self.assertEqual(only(plan(case()), runs)["other_tasks_share"], 0.75)


class Format(unittest.TestCase):
    def test_bad_runs_are_refused(self):
        disordered = run(1)
        disordered["times"]["T1"] = 0
        two = plan(case(runs=2))
        for name, runs in {"missing": [run(1)], "twice": [run(1), run(1)], "unplanned": [run(1), run(3)],
                           "order": [disordered, run(2)], "field": [run(1, extra=1), run(2)],
                           "path in cause": [run(1, cause="logs/run-1.txt"), run(2)],
                           "float time": [run(1, times={"T0": 1.5}), run(2)],
                           "huge time": [run(1, times={"T0": 10**400}), run(2)],
                           "nan load": [run(1, foreign_load=float("nan")), run(2)],
                           "tasks": [run(1, tasks_ok=4), run(2)],
                           "case": [run(1, name="other"), run(2)]}.items():
            with self.subTest(name), self.assertRaises(ValueError):
                evaluate(two, runs)

    def test_bad_plans_are_refused(self):
        for name, raw in {"no limit": plan(case(limit_s=None)), "duplicate": plan(case(), case()),
                          "limit without time": plan(case(expected="limited")), "no cases": plan(),
                          "version": plan(case(), version=2), "class": plan(case(), hardware_class="laptop"),
                          "zero runs": plan(case(runs=0)), "no image check": plan(case(), synthetic=False)}.items():
            with self.subTest(name), self.assertRaises(ValueError):
                rr.load_plan(raw)

    def test_a_real_series_needs_its_own_passing_image_check(self):
        def attempt(given=True, **changes):
            result = json.dumps({"format": "recovery-image-check", "passed": True, "kernel_sha256": "b" * 64,
                                 "hardware_class": "vm-kvm", "hardware_label": "synthetic"} | changes).encode()
            raw = plan(case(runs=1), synthetic=False, image_check_sha256=sha256_bytes(result))
            head = {"format": "recovery-runs", "version": 1, "plan_sha256": sha256_bytes(raw)}
            return rr.evaluate(raw, "\n".join(map(json.dumps, [head, run(1)])).encode(), result if given else None)
        self.assertFalse(attempt()["synthetic"])
        for changes in ({"given": False}, {"passed": False}, {"kernel_sha256": "d" * 64}, {"hardware_class": "physical"}):
            with self.subTest(changes), self.assertRaisesRegex(ValueError, "image check"):
                attempt(**changes)

    def test_runs_of_another_plan_are_refused(self):
        head = {"format": "recovery-runs", "version": 1, "plan_sha256": "0" * 64}
        with self.assertRaisesRegex(ValueError, "does not match this plan"):
            rr.evaluate(plan(case(runs=1)), "\n".join(map(json.dumps, [head, run(1)])).encode())

    def test_command_writes_a_marked_report(self):
        raw = plan(case(runs=1))
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            (root / "plan.json").write_bytes(raw)
            head = {"format": "recovery-runs", "version": 1, "plan_sha256": sha256_bytes(raw)}
            (root / "runs.jsonl").write_text("\n".join(map(json.dumps, [head, run(1)])))
            done = subprocess.run([sys.executable, "-B", str(TOOLS / "recovery_report.py"), str(root / "plan.json"),
                                   str(root / "runs.jsonl"), "--output", str(root / "report.json")],
                                  capture_output=True, text=True, check=True, timeout=60)
            self.assertIn("SYNTHETIC", done.stdout)
            self.assertTrue(json.loads((root / "report.json").read_text())["synthetic"])


if __name__ == "__main__":
    unittest.main()
