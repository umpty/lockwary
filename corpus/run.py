"""Runs lockwary over every pair of neighbouring versions of a lock file.

usage: run.py LOCKWARY DIRECTORY REPOS RESULT
"""
import collections
import glob
import json
import os
import subprocess
import sys

binary, directory, repos, result = sys.argv[1:5]
locks = dict(line.split() for line in open(repos) if line.strip())
locks = {name.replace("/", "__"): lock for name, lock in locks.items()}
rows = []
for path in sorted(glob.glob(os.path.join(directory, "*.commits"))):
    name = os.path.basename(path)[: -len(".commits")]
    lock = locks.get(name)
    if lock is None:
        continue
    commits = open(path).read().split()
    for newer, older in zip(commits, commits[1:]):
        run = subprocess.run(
            [binary, "--json", "--file", lock, f"{older}..{newer}"],
            cwd=os.path.join(directory, name),
            capture_output=True,
            text=True,
            timeout=300,
            check=False,
        )
        try:
            document = json.loads(run.stdout)
        except ValueError:
            document = {"error": run.stderr[:300]}
        rows.append({"repo": name, "lock": lock, "older": older, "newer": newer, "exit": run.returncode, "document": document})
with open(result, "w") as out:
    json.dump(rows, out)
by_exit = collections.Counter(row["exit"] for row in rows)
by_format = collections.Counter((row["lock"].rsplit("/", 1)[-1], row["exit"]) for row in rows)
print("pairs", len(rows), "exit codes", dict(by_exit))
for key, count in sorted(by_format.items()):
    print(" ", key, count)
for row in rows:
    for finding in row["document"].get("findings", []):
        if finding["severity"] == "STRONG" and not finding["accepted"]:
            print("STRONG", row["repo"], row["newer"][:10], finding["file"], finding["package"], finding["version"], finding["message"])
