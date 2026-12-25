#!/usr/bin/env python3
"""What programs cost for a while: processor, wake-ups, graphics chip, memory.
usage: cost.py <seconds> <name>=<pid>…   (THREADS=5 details the busiest threads)"""
import glob, os, sys, time

def threads(pid):
    found = {}
    for t in glob.glob(f"/proc/{pid}/task/*"):
        try:
            stat = open(t + "/stat").read()
            wakes = sum(int(l.split()[1]) for l in open(t + "/status") if l.startswith("voluntary"))
            found[t.split("/")[-1]] = (stat[stat.index("(") + 1:stat.rindex(")")], int(open(t + "/schedstat").read().split()[0]), wakes)
        except (FileNotFoundError, ProcessLookupError): pass
    return found

def chip(pid):
    seen = {}
    for f in glob.glob(f"/proc/{pid}/fdinfo/*"):
        try: lines = open(f).read().splitlines()
        except OSError: continue
        client = next((l.split()[1] for l in lines if l.startswith("drm-client-id")), None)
        for l in lines:
            if client and l.startswith("drm-engine-"): seen[client, l.split(":")[0]] = int(l.split()[1])
    return sum(seen.values())

def memory(pid): return {l.split()[0][:-1]: int(l.split()[1]) / 1024 for l in open(f"/proc/{pid}/smaps_rollup") if l.startswith(("Pss:", "Private_Dirty:"))}

seconds, programs = float(sys.argv[1]), [a.split("=") for a in sys.argv[2:]]
before, start = {n: (threads(p), chip(p)) for n, p in programs}, time.monotonic()
time.sleep(seconds); took = time.monotonic() - start
for n, p in programs:
    try: now, busy, m = threads(p), chip(p), memory(p)
    except FileNotFoundError: print(f"{n}: it ended"); continue
    was = before[n][0]
    each = [(now[t][0], (now[t][1] - was.get(t, (0, 0, 0))[1]) / took / 1e7, (now[t][2] - was.get(t, (0, 0, 0))[2]) / took) for t in now]
    print(f"{n:9} processor {sum(e[1] for e in each):5.1f} %   wake-ups {sum(e[2] for e in each):5.0f}/s   chip {(busy - before[n][1]) / took / 1e6:6.1f} ms/s   memory {m['Pss']:4.0f} MB ({m['Private_Dirty']:.0f} its own)")
    for e in sorted(each, key=lambda e: -e[1])[:int(os.environ.get("THREADS", 0))]: print(f"     {e[0]:18}{e[1]:6.2f} %{e[2]:6.0f}/s")
