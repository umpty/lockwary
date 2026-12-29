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
def sort(row):
    code = row["exit"]
    if code == 0:
        return "read in full, nothing that an update cannot explain"
    if code == 1:
        return "STRONG"
    return "not read in full (exit %d)" % code


counts = collections.Counter(sort(row) for row in rows)
print("pairs", len(rows), "in", len({row["repo"] for row in rows}), "repositories")
for kind, count in sorted(counts.items()):
    print(" ", count, kind)
by_format = collections.Counter((row["lock"].rsplit("/", 1)[-1], sort(row)) for row in rows)
for key, count in sorted(by_format.items()):
    print("   ", key[0], count, key[1])
print("ordinary changes of packages", sum(row["document"].get("ordinary_changes", 0) for row in rows))
missing = sum(1 for row in rows if any("could not be read" in item for file in row["document"].get("files", []) for item in file.get("not_checked", [])))
print("pairs where a manifest could not be read", missing)
print("pairs with a LOOK", sum(1 for row in rows if any(f["severity"] == "LOOK" for f in row["document"].get("findings", []))))
for row in rows:
    for finding in row["document"].get("findings", []):
        if finding["severity"] == "STRONG" and not finding["accepted"]:
            print("STRONG", row["repo"], row["newer"][:10], finding["file"], finding["package"], finding["version"], finding["message"])
    for file in row["document"].get("files", []):
        for item in file.get("not_fully_read", [])[:1] + [error["why"] for error in file.get("errors", [])][:1]:
            print("UNREAD", row["repo"], row["newer"][:10], file["path"], item)
