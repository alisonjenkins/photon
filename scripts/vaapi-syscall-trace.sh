#!/usr/bin/env bash
# What this machine's graphics driver asks of the system while it decodes H.264: every system
# call and ioctl by stage and by thread, and the files it opens (spec 010, "Finding the list
# in the first place"). Decodes on the graphics card for a few seconds, so not while it is
# in use for something that matters.
#
# usage: scripts/vaapi-syscall-trace.sh [folder for the raw trace]
set -euo pipefail
out="${1:-$(mktemp -d)}"
mkdir -p "$out"

cargo build --release -p photon-codec --example vaapi_syscall_trace
program="${CARGO_TARGET_DIR:-target}/release/examples/vaapi_syscall_trace"

# The environment a decoder child gets.
timeout 60 env -i ${LD_LIBRARY_PATH:+LD_LIBRARY_PATH="$LD_LIBRARY_PATH"} \
    "$(command -v strace)" -f -y -X verbose -s 80 -o "$out/trace" "$program" 2>"$out/stages"
cat "$out/stages"

python3 - "$out/trace" <<'PY'
import collections, re, sys

stage, stages = "start", collections.OrderedDict()
threads, names, opened = [], {}, collections.OrderedDict()
for line in open(sys.argv[1], errors="replace"):
    pid, _, rest = line.partition(" ")
    rest = rest.strip()
    if pid not in threads:
        threads.append(pid)
    who = "main" if pid == threads[0] else "other"
    mark = re.search(r'write\(2.*"@@ ([^"\\]*)', rest)
    if mark:
        stage = mark.group(1)
        continue
    named = re.match(r'prctl\(\S*PR_SET_NAME\S*(?: \S*)?, "([^"]*)"', rest)
    if named:
        names[pid] = named.group(1)
    call = re.match(r"(\w+)\((.*)", rest)
    if not call:
        continue
    name, args = call.groups()
    if name == "ioctl":
        parts = args.split(", ")
        name = "ioctl " + " ".join(parts[1:2])[:90]
    elif name in ("mmap", "mprotect") and "PROT_EXEC" in args:
        name += " (executable)"
    if name.startswith(("open", "readlink", "stat", "newfstatat", "access", "faccessat")):
        path = re.search(r'"([^"]*)"', args)
        result = "ok" if not re.search(r"= -1", rest) else "refused"
        if path:
            opened.setdefault((stage, name, path.group(1), result), 0)
    stages.setdefault(stage, collections.Counter())[(who, name)] += 1

print("\n== threads:", len(threads), "names:", sorted(set(names.values())))
for stage, calls in stages.items():
    print(f"\n== {stage}")
    for (who, name), count in sorted(calls.items()):
        print(f"{count:7} {who:5} {name}")
print("\n== files, in order")
for (stage, name, path, result) in opened:
    if stage != "start":
        print(f"{stage[:28]:28} {name:10} {result:7} {path}")
PY
echo "raw trace: $out/trace"
