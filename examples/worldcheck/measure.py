"""Measure each WorldCheck host separately on Android. No screenshots or global resets."""
import argparse
import re
import statistics
import subprocess
import time

HOSTS = {
    "rust": ("net.drawnui.worldcheck", "com.google.androidgamesdk.GameActivity"),
    "maui": ("net.drawnui.worldsmoke", ".MainActivity"),
}


def shell(command):
    return subprocess.check_output(["adb", "shell", command], text=True, timeout=20).strip()


def timestamps(layer):
    # Android 11 SurfaceFlinger latency output includes pending and empty slots.
    rows = shell("dumpsys SurfaceFlinger --latency '" + layer + "'").splitlines()
    return {int(p[1]) for row in rows if len(p := row.split()) == 3
            and p[1].isdigit() and 0 < int(p[1]) < 2**62}


def measure(name, seconds, pace=False):
    package, activity = HOSTS[name]
    if not any("mResumedActivity" in s and "launcher" in s.lower()
               for s in shell("dumpsys activity activities").splitlines()):
        raise RuntimeError("Start on launcher with test packages stopped")
    if shell("pidof " + package + " || true"):
        raise RuntimeError("Stop " + package + " before measuring")
    clock = " --ez pace true" if pace and name == "maui" else ""
    shell(f"am start -W -n {package}/{activity} --ez combined true{clock}")
    try:
        time.sleep(5)
        if clock:
            pid = shell("pidof " + package)
            if not pid.isdigit():
                raise RuntimeError("Missing unique app process for " + package)
        layers = [s for s in shell("dumpsys SurfaceFlinger --list").splitlines()
                  if package in s and "'" not in s]
        layer = max(layers, key=lambda s: max(timestamps(s), default=0))
        previous = timestamps(layer)
        if not previous:
            raise RuntimeError("No presentation timestamps on " + layer)
        start = max(previous)
        all_times = {start}
        until = time.monotonic() + seconds
        while time.monotonic() < until:
            time.sleep(.8)
            current = timestamps(layer)
            if not previous.intersection(current):
                raise RuntimeError("Discontinuous presentation history")
            all_times.update(t for t in current if t > start)
            previous = current
        seq = sorted(all_times)
        if len(seq) < 3:
            raise RuntimeError("Insufficient presentations")
        ms = sorted((b - a) / 1e6 for a, b in zip(seq, seq[1:]))
        if seconds >= 60:
            for offset in range(0, seconds - 29, 30):
                begin = start + offset * 10**9
                window = [t for t in seq if begin <= t < begin + 30 * 10**9]
                if len(window) < 2:
                    raise RuntimeError("Insufficient presentations in sustained run")
                intervals = sorted((b - a) / 1e6 for a, b in zip(window, window[1:]))
                print(f"{name} {offset}-{offset+30}s {1000/statistics.mean(intervals):.2f} FPS "
                      f"p95 {intervals[len(intervals)*95//100]:.2f} ms", flush=True)
        memory = re.search(r"TOTAL PSS:\s+(\d+)", shell("dumpsys meminfo " + package))
        pss = memory.group(1) if memory else "unavailable"
        print(f"{name} {len(ms)} intervals {1000/statistics.mean(ms):.2f} FPS "
              f"median {statistics.median(ms):.2f} ms p95 {ms[len(ms)*95//100]:.2f} ms "
              f"PSS {pss} KiB, layer {layer}", flush=True)
        if clock:
            log = shell(f"logcat -d --pid={pid} -s WorldSmoke:I")
            report = next((line for line in log.splitlines() if "callback intervals=" in line), None)
            if report is None:
                raise RuntimeError("No callback report. Check pace host version or increase --seconds.")
            print(report, flush=True)
    finally:
        shell("am force-stop " + package)
        time.sleep(1)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("hosts", choices=HOSTS, nargs="+")
    parser.add_argument("--seconds", type=int, default=12)
    parser.add_argument("--pace", action="store_true", help="Collect MAUI callback statistics too (allow 450 frames)")
    args = parser.parse_args()
    for host in args.hosts:
        measure(host, args.seconds, args.pace)
