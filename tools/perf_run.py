"""One measured run of the client on Windows: a copy of a save, a fixed route (tools/perf_run.lua), numbers per phase.

  python tools/perf_run.py --exe target/release/zomboid-client.exe --save <save folder> --name base-720
         [--size 1280x720] [--fps 60 | --fps uncapped] [-- extra client arguments]

It runs in <repo>/target/perf/<name>/ (an isolated --cachedir, muted, no focus), refuses to start while a client or the
game is open, says when a compiler or an oracle runs beside it, and stops only the process it started.
"""
import argparse, csv, ctypes, os, re, shutil, subprocess, sys, threading, time
from ctypes import wintypes
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
MIB = 1 << 20


class Memory(ctypes.Structure):  # PROCESS_MEMORY_COUNTERS_EX
    _fields_ = [("cb", wintypes.DWORD), ("faults", wintypes.DWORD)] + [
        (n, ctypes.c_size_t) for n in ("peak_ws", "ws", "a", "b", "c", "d", "pagefile", "peak_pagefile", "private")]


def running():
    out = subprocess.run(["tasklist", "/fo", "csv", "/nh"], capture_output=True, text=True, errors="replace").stdout
    return [r[0].lower() for r in csv.reader(out.splitlines()) if r]


def cpu_seconds(handle):
    t = [wintypes.FILETIME() for _ in range(4)]
    ctypes.windll.kernel32.GetProcessTimes(handle, *map(ctypes.byref, t))
    return sum((f.dwHighDateTime << 32 | f.dwLowDateTime) / 1e7 for f in t[2:])


def rank(v, p):
    v = sorted(v)
    return v[min(len(v) - 1, max(0, -int(-len(v) * p // 1) - 1))]


def main():
    argv = sys.argv[1:]
    extra = argv[argv.index("--") + 1:] if "--" in argv else []
    a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    a.add_argument("--exe", required=True, type=Path)
    a.add_argument("--save", required=True, type=Path)
    a.add_argument("--name", required=True)
    a.add_argument("--size", default="1280x720")
    a.add_argument("--fps", default="60")
    a.add_argument("--options", type=Path, default=None, help="options.ini to start from (default: the save's profile)")
    o = a.parse_args(argv[:argv.index("--")] if "--" in argv else argv)
    busy = running()
    if any(n.startswith(("zomboid-client", "projectzomboid")) for n in busy):
        sys.exit("a client or the game is already open: not starting")
    run = REPO / "target" / "perf" / o.name
    shutil.rmtree(run, ignore_errors=True)
    (run / "Saves" / "Sandbox").mkdir(parents=True)
    shutil.copytree(o.save, run / "Saves" / "Sandbox" / "perf")
    exe = Path(shutil.copy(o.exe, run / "zomboid-client.exe"))  # a running exe would block other builds
    w, h = o.size.split("x")
    ini = {"width": w, "height": h, "fullScreen": "false", "borderless": "false", "uncappedFPS": str(o.fps == "uncapped").lower(),
           "frameRate": "60" if o.fps == "uncapped" else o.fps, "vsync": "false"}
    text = (o.options or o.save.resolve().parents[2] / "options.ini").read_text(encoding="utf-8")
    for k, v in ini.items():
        text = re.sub(rf"(?m)^{k}=.*$", f"{k}={v}", text)
    (run / "options.ini").write_text(text, encoding="utf-8")
    frames, res = run / "frames.csv", run / "resources.csv"
    cmd = [exe, REPO.parent, "--menu", "--cachedir", run, "--menu-save", "perf", "--auto-click", "--mute", "--no-focus", "--start-phases",
           "--menu-lua", REPO / "tools" / "perf_run.lua", "--profile", "--profile-output", frames, "--memory-profile-output", res, *extra]
    t0 = time.time()
    p = subprocess.Popen([str(c) for c in cmd], cwd=run, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True,
                         encoding="utf-8", errors="replace")
    (run / "pid").write_text(str(p.pid))  # for a profiler attached beside it
    marks, first, notes = [("load", t0)], [None], run / "Lua" / "perf_run.txt"

    def reader():
        with open(run / "log.txt", "w", encoding="utf-8") as log:
            for line in p.stdout:
                now = time.time()
                log.write(f"{now - t0:8.2f} {line}")
                log.flush()
                if "first world frame:" in line:
                    first[0] = now
    th = threading.Thread(target=reader, daemon=True)
    th.start()
    gpu, vram = None, []

    def gpu_reader():
        head = None
        for line in gpu.stdout:
            row = next(csv.reader([line]), [])[1:]
            if head is None and row:
                head = ["Dedicated" in c for c in row]
                continue
            try:
                v = [float(c) for c in row]
            except ValueError:
                continue
            if v:
                vram.append((time.time(), sum(x for x, m in zip(v, head) if m), sum(x for x, m in zip(v, head) if not m)))
    handle, samples, others = int(p._handle), [], set()
    psapi = ctypes.windll.psapi
    psapi.GetProcessMemoryInfo.argtypes = [wintypes.HANDLE, ctypes.c_void_p, wintypes.DWORD]
    peak = Memory()
    while p.poll() is None and marks[-1][0] != "end" and time.time() - t0 < 150:
        if notes.exists():
            phases = [l.split() for l in notes.read_text().splitlines() if " PHASE " in l]
            marks[1:] = [(l[2], float(l[0]) / 1000) for l in phases if len(l) == 3]
        if gpu is None and len(marks) > 1:  # typeperf only takes the instances that exist when it starts
            gpu = subprocess.Popen(["typeperf", "-si", "2", rf"\GPU Process Memory(pid_{p.pid}*)\Dedicated Usage",
                                    rf"\GPU Engine(pid_{p.pid}*engtype_3D)\Utilization Percentage"],
                                   stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
            threading.Thread(target=gpu_reader, daemon=True).start()
        m = Memory(cb=ctypes.sizeof(Memory))
        if psapi.GetProcessMemoryInfo(handle, ctypes.byref(m), m.cb):
            samples.append((time.time(), m.private, m.ws, cpu_seconds(handle)))
            peak = m
        if len(samples) % 10 == 1:
            others |= {n for n in running() if n in ("rustc.exe", "java.exe", "cl.exe", "link.exe")}
        time.sleep(0.5)
    alive = p.poll() is None
    if marks[-1][0] != "end":
        print(f"the route did not end (exit code {p.poll()}): see {run / 'log.txt'}")
        marks.append(("end", time.time()))
    if alive:  # the window's close button: the profilers flush and the copy of the save is written
        subprocess.run(["taskkill", "/pid", str(p.pid)], capture_output=True)
        try:
            p.wait(30)
        except subprocess.TimeoutExpired:
            p.kill()
    if gpu:
        gpu.kill()
    th.join(5)
    print(f"## {o.name}: {o.size}, fps {o.fps}, {' '.join(extra) or 'no extra arguments'}")
    if others:
        print(f"   NOT CLEAN: {', '.join(sorted(others))} ran beside it")
    if first[0]:
        print(f"   process start -> first world frame: {first[0] - t0:.1f} s (no human pause: --auto-click)")
    print(f"   peak private {peak.peak_pagefile / MIB:.0f} MiB, peak working set {peak.peak_ws / MIB:.0f} MiB")
    rows = list(csv.DictReader(open(frames))) if frames.exists() else []
    base = frames.stat().st_ctime if rows else 0
    print("   phase      frames  fps   interval p50/p95/p99/max ms      work mean/p95/p99/max ms         commits  cpu cores  private  ws    vram MiB  gpu %")
    for (name, s), (_, e) in zip(marks, marks[1:]):
        s += 0 if name == "load" else 2  # what the phase change itself costs is not the phase
        sm = [x for x in samples if s <= x[0] <= e]
        if len(sm) < 2:
            continue
        cores = (sm[-1][3] - sm[0][3]) / (sm[-1][0] - sm[0][0])
        mem = "%6.0f %6.0f" % tuple(sum(x[i] for x in sm[-6:]) / len(sm[-6:]) / MIB for i in (1, 2))
        gm = [v for v in vram if s <= v[0] <= e]
        gm = f"{gm[-1][1] / MIB:6.0f}  {sum(v[2] for v in gm) / len(gm):5.1f}" if gm else "     -"
        fr = [r for r in rows if s <= base + float(r["elapsed_ms"]) / 1000 <= e] if name != "load" else []
        if fr:
            iv = [float(r["interval_ms"]) for r in fr]
            wk = [float(r["cpu_ms"]) + float(r["session_ms"]) - float(r["acquire_ms"]) for r in fr]
            f = lambda v: "/".join("%.1f" % rank(v, q) for q in (.5, .95, .99, 1))
            g = "/".join(["%.2f" % (sum(wk) / len(wk))] + ["%.1f" % rank(wk, q) for q in (.95, .99, 1)])
            print(f"   {name:10} {len(fr):6} {1000 * len(iv) / sum(iv):5.0f}  {f(iv):30}  {g:32} {sum(int(r['commits']) for r in fr):5}  {cores:6.2f}   {mem}  {gm}")
        else:
            print(f"   {name:10} {'':81} {cores:6.2f}   {mem}  {gm}")


if __name__ == "__main__":
    main()
