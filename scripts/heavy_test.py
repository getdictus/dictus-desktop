#!/usr/bin/env python3
"""Tests of scripts/heavy.sh: python3 scripts/heavy_test.py (Linux, a few seconds, no dependency).

Each test uses its own lock file in a temporary directory, never the machine's lock.
"""

import fcntl
import os
import pty
import shutil
import signal
import subprocess
import tempfile
import time
import unittest

HEAVY = os.path.join(os.path.dirname(os.path.abspath(__file__)), "heavy.sh")
NOT_STARTED = 75


@unittest.skipUnless(shutil.which("flock") and os.path.isdir("/proc/self/fdinfo"), "needs flock and /proc")
class HeavyTest(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp(prefix="heavy-test-")
        self.addCleanup(shutil.rmtree, self.dir)
        self.lock = os.path.join(self.dir, "lock file")
        self.env = dict(
            os.environ,
            HEAVY=HEAVY,
            LOCK=self.lock,
            HEAVY_LOCK_FILE=self.lock,
            HEAVY_MIN_FREE_MB="0",
            HEAVY_WAIT_SECS="10",
        )

    def path(self, name):
        return os.path.join(self.dir, name)

    def start(self, *args, **env):
        process = subprocess.Popen(
            args,
            env={**self.env, **env},
            cwd=self.dir,
            text=True,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
        )
        self.addCleanup(process.communicate)
        return process

    def run_cmd(self, *args, **env):
        process = self.start(*args, **env)
        out, err = process.communicate(timeout=20)
        return process.returncode, out, err

    def heavy(self, *args, **env):
        return self.run_cmd(HEAVY, *args, **env)

    def hold_lock(self):
        """Hold it from a process beside heavy.sh: held by this one, it would be a caller's lock."""
        holder = subprocess.Popen(
            ["flock", "-o", self.lock, "sh", "-c", "echo held; read _"],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            text=True,
        )
        self.addCleanup(holder.communicate)
        holder.stdout.readline()
        return holder

    def lock_is_free(self):
        with open(self.lock, "a") as probe:
            try:
                fcntl.flock(probe, fcntl.LOCK_EX | fcntl.LOCK_NB)
                return True
            except BlockingIOError:
                return False

    def wait_until(self, condition, what):
        deadline = time.monotonic() + 8
        while not condition():
            self.assertLess(time.monotonic(), deadline, f"timed out: {what}")
            time.sleep(0.02)

    def wait_for_file(self, name):
        self.wait_until(lambda: os.path.exists(self.path(name)), name)

    def set_free_mb(self, mb):
        with open(self.path("meminfo.new"), "w") as f:
            f.write(f"MemTotal: 99999999 kB\nMemAvailable: {mb * 1024} kB\n")
        os.replace(self.path("meminfo.new"), self.path("meminfo"))
        return {"HEAVY_TEST_MEMINFO": self.path("meminfo")}

    # The command

    def test_exit_code_and_arguments(self):
        rc, out, _ = self.heavy("sh", "-c", 'printf "[%s]" "$@"; exit 7', "_", "a b", "", "*")
        self.assertEqual((rc, out), (7, "[a b][][*]"))

    def test_stdin_reaches_the_command(self):
        done = subprocess.run([HEAVY, "cat"], env=self.env, input="hi", capture_output=True, text=True)
        self.assertEqual((done.returncode, done.stdout), (0, "hi"))

    def test_unknown_command(self):
        self.assertEqual(self.heavy("no-such-command")[0], 127)

    def test_usage_errors(self):
        self.assertEqual(self.heavy()[0], 64)
        self.assertEqual(self.heavy("true", HEAVY_WAIT_SECS="soon")[0], 64)
        self.assertEqual(self.heavy("true", HEAVY_LOCK_FILE=self.path("no/dir"))[0], 73)

    # The lock

    def test_command_runs_under_the_lock(self):
        self.assertNotEqual(self.heavy("flock", "-n", self.lock, "true")[0], 0)
        self.assertTrue(self.lock_is_free())

    def test_two_runs_follow_each_other(self):
        step = 'echo "in" >> log; sleep 0.4; echo "out" >> log'
        runs = [self.start(HEAVY, "sh", "-c", step) for _ in range(2)]
        for run in runs:
            run.communicate(timeout=20)
            self.assertEqual(run.returncode, 0)
        with open(self.path("log")) as log:
            self.assertEqual(log.read().split(), ["in", "out", "in", "out"])

    def test_waits_for_a_plain_flock_then_runs(self):
        holder = self.start("flock", self.lock, "sh", "-c", "touch held; sleep 0.5; touch released")
        self.wait_for_file("held")
        rc, _, err = self.heavy("test", "-e", "released")
        self.assertEqual(rc, 0)
        self.assertIn("waiting for", err)
        holder.communicate()

    def test_lock_timeout(self):
        holder = self.hold_lock()
        rc, _, err = self.heavy("touch", "ran", HEAVY_WAIT_SECS="1")
        self.assertEqual(rc, NOT_STARTED)
        self.assertFalse(os.path.exists(self.path("ran")))
        self.assertIn(f"pid {holder.pid} (flock)", err)
        self.assertIn("HEAVY_WAIT_SECS", err)

    def test_daemon_left_behind_does_not_keep_the_lock(self):
        for prefix in ([], ["flock", self.lock]):
            rc, _, _ = self.run_cmd(*prefix, HEAVY, "sh", "-c", "sleep 3 > /dev/null 2>&1 &")
            self.assertEqual(rc, 0)
            self.assertTrue(self.lock_is_free(), prefix)

    # Free RAM

    def test_ram_timeout(self):
        rc, _, err = self.heavy("touch", "ran", HEAVY_MIN_FREE_MB="500", HEAVY_WAIT_SECS="1", **self.set_free_mb(123))
        self.assertEqual(rc, NOT_STARTED)
        self.assertFalse(os.path.exists(self.path("ran")))
        for expected in ("123 MB", "500 MB", "HEAVY_MIN_FREE_MB"):
            self.assertIn(expected, err)

    def test_lock_is_free_while_waiting_for_ram(self):
        run = self.start(HEAVY, "touch", "ran", HEAVY_MIN_FREE_MB="500", **self.set_free_mb(123))
        self.assertIn("waiting for RAM", run.stderr.readline())
        self.assertTrue(self.lock_is_free())
        self.set_free_mb(900)
        run.communicate(timeout=20)
        self.assertEqual(run.returncode, 0)
        self.assertTrue(os.path.exists(self.path("ran")))

    def test_ram_is_checked_after_the_lock_is_taken(self):
        holder = self.hold_lock()
        run = self.start(
            HEAVY, "touch", "ran", HEAVY_MIN_FREE_MB="500", HEAVY_WAIT_SECS="2", **self.set_free_mb(900)
        )
        self.assertIn("waiting for", run.stderr.readline())
        self.set_free_mb(123)
        holder.communicate()
        run.communicate(timeout=20)
        self.assertEqual(run.returncode, NOT_STARTED)
        self.assertFalse(os.path.exists(self.path("ran")))

    # Under a caller that holds the lock

    def test_nested_calls_do_not_block(self):
        callers = {
            "heavy.sh": [HEAVY],
            "flock": ["flock", self.lock],
            "flock -o": ["flock", "-o", self.lock],
            "flock 9": ["bash", "-c", 'exec 9> "$LOCK"; flock 9; "$@"; exit $?', "_"],
        }
        for name, caller in callers.items():
            rc, out, err = self.run_cmd(*caller, HEAVY, "sh", "-c", "echo ran; exit 5", HEAVY_WAIT_SECS="1")
            self.assertEqual((rc, out), (5, "ran\n"), f"{name}: {err}")

    def test_another_lock_does_not_count(self):
        self.hold_lock()
        other = self.path("other")
        rc, _, _ = self.run_cmd("flock", other, HEAVY, "true", HEAVY_WAIT_SECS="1")
        self.assertEqual(rc, NOT_STARTED)

    def test_a_past_holder_does_not_count(self):
        """A process started under heavy.sh keeps its environment after that lock is released."""
        script = 'while [ ! -e go ]; do sleep 0.05; done; "$HEAVY" true; echo $? > rc.new; mv rc.new rc'
        rc, _, _ = self.heavy("sh", "-c", '(sh -c "$1") > /dev/null 2>&1 &', "_", script, HEAVY_WAIT_SECS="1")
        self.assertEqual(rc, 0)
        self.hold_lock()
        open(self.path("go"), "w").close()
        self.wait_for_file("rc")
        with open(self.path("rc")) as f:
            self.assertEqual(int(f.read()), NOT_STARTED)

    # Signals

    def test_signals_reach_the_command(self):
        for name in ("TERM", "INT", "HUP"):
            script = f"trap 'echo got; exit 9' {name}; echo ready; while :; do sleep 0.05; done"
            run = self.start(HEAVY, "bash", "-c", script)
            self.assertEqual(run.stdout.readline(), "ready\n")
            run.send_signal(getattr(signal, f"SIG{name}"))
            out, _ = run.communicate(timeout=20)
            self.assertEqual((run.returncode, out), (9, "got\n"), name)
            self.assertTrue(self.lock_is_free())

    def test_signal_ends_the_wait(self):
        self.hold_lock()
        run = self.start(HEAVY, "touch", "ran")
        run.stderr.readline()
        run.terminate()
        started = time.monotonic()
        run.communicate(timeout=20)
        self.assertEqual(run.returncode, 143)
        self.assertLess(time.monotonic() - started, 2)
        self.assertFalse(os.path.exists(self.path("ran")))

    def test_ctrl_c_in_a_terminal_arrives_once(self):
        script = "trap 'echo got' INT; echo ready; for i in 1 2 3 4 5 6; do sleep 0.1; done; exit 9"
        pid, terminal = pty.fork()
        if pid == 0:
            os.execvpe(HEAVY, [HEAVY, "bash", "-c", script], self.env)
        output = b""
        try:
            while chunk := os.read(terminal, 1024):
                if b"ready" not in output and b"ready" in output + chunk:
                    os.write(terminal, b"\x03")
                output += chunk
        except OSError:
            pass  # Linux reports the end of a terminal as EIO.
        os.close(terminal)
        self.assertEqual(os.waitstatus_to_exitcode(os.waitpid(pid, 0)[1]), 9)
        self.assertEqual(output.count(b"got"), 1, output)

    # Machines without the lock

    def assert_runs_unguarded(self, **env):
        self.hold_lock()
        rc, out, err = self.heavy("sh", "-c", "echo ran; exit 3", **env)
        self.assertEqual((rc, out), (3, "ran\n"))
        self.assertEqual(len(err.splitlines()), 1, err)
        self.assertIn("warning", err)

    def test_without_flock(self):
        for tool in ("bash", "sh"):
            os.symlink(shutil.which(tool), self.path(tool))
        self.assert_runs_unguarded(PATH=self.dir)

    def test_without_meminfo(self):
        """macOS with flock from Homebrew."""
        self.assert_runs_unguarded(HEAVY_TEST_MEMINFO=self.path("missing"))


if __name__ == "__main__":
    unittest.main()
