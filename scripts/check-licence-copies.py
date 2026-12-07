#!/usr/bin/env python3
"""
Checks the licence texts WiFi Screen Streaming for Android carries (app/src/main/assets/licenses):

  - every copy of an upstream text is byte for byte the file that
    scripts/licence-copies.lock pins (line endings made LF);
  - the program's own licence is LICENSE.md, and the WFSS texts are the
    bundle's (wfss/LICENSE, wfss/THIRD_PARTY_NOTICES.md);
  - every file of the folder is listed in its README.txt and in files.txt
    (the list the app reads), and both list nothing that is not there;
  - no line of the lock is still to be pinned ("-").

Run, online, by .github/workflows/release.yml for every v* tag; the build runs
the offline part as the Gradle task verifyLicenceCopies. Run it by hand any time.

  --online           also read each upstream file at the pinned commit (it must
                     be the pinned one) and today (a change is reported: read
                     it, then update the copy and the lock).
  An upstream file written FILE#Lstart-Lend is an excerpt: those lines only.
  --fetch NAME --commit COMMIT
                     make the copy of the line NAME from its upstream file at
                     COMMIT, and print the line to put in the lock.

Texts are compared with their line endings made LF (CRLF and CR become LF):
the same licence with Windows line endings is the same licence, and git may
change them on the way.

Exit status 0 when everything agrees, 1 otherwise. Not legal advice.
"""

import argparse
import base64
import hashlib
import os
import sys
import urllib.request

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LOCK = os.path.join(ROOT, "scripts", "licence-copies.lock")
FOLDER = os.path.join(ROOT, "app", "src", "main", "assets", "licenses")
README = os.path.join(FOLDER, "README.txt")
FILES = os.path.join(FOLDER, "files.txt")

# Files of the folder that are not upstream copies: (copy, the file it must equal).
OWN = {
    "wifi-screen-streaming/LICENSE.txt": "LICENSE.md",
    "WFSS-MIT.txt": "wfss/LICENSE",
    "WFSS-THIRD-PARTY.txt": "wfss/THIRD_PARTY_NOTICES.md",
}
# Written for this program, checked only for being listed.
WRITTEN = {"README.txt", "files.txt", "wifi-screen-streaming/NOTICE.txt"}

problems = []


def problem(message):
    problems.append(message)
    print("FAIL  " + message)


def ok(message):
    print("ok    " + message)


def lf(data):
    return data.replace(b"\r\n", b"\n").replace(b"\r", b"\n")


def text_sha256(data):
    """SHA-256 of a text with its line endings made LF."""
    return hashlib.sha256(lf(data)).hexdigest()


def entries():
    out = []
    with open(LOCK, encoding="utf-8") as f:
        for line in f:
            line = line.strip()
            if not line or line.startswith("#"):
                continue
            fields = line.split()
            if len(fields) != 6:
                problem("scripts/licence-copies.lock: a line needs 6 fields: %s" % line)
                continue
            out.append(dict(zip(("name", "repository", "commit", "file", "sha256", "copy"), fields)))
    return out


def raw(repository, ref, path):
    """The file at ref, from GitHub or from a Gitiles server (googlesource).
    FILE#Lstart-Lend: only those lines (an excerpt that holds the licence)."""
    lines = None
    if "#L" in path:
        path, span = path.split("#L", 1)
        start, end = span.split("-L")
        lines = (int(start), int(end))
    if repository.startswith("https://github.com/"):
        base = repository[: -len(".git")] if repository.endswith(".git") else repository
        url = base.replace("https://github.com/", "https://raw.githubusercontent.com/") + "/%s/%s" % (ref, path)
        decode = False
    elif ".googlesource.com/" in repository:
        url = repository.rstrip("/") + "/+/%s/%s?format=TEXT" % (ref, path)
        decode = True
    else:
        raise ValueError("no way to read files from %s" % repository)
    request = urllib.request.Request(url, headers={"User-Agent": "wifi-screen-streaming-licence-copies"})
    with urllib.request.urlopen(request, timeout=60) as response:
        data = response.read()
    data = base64.b64decode(data) if decode else data
    if lines:
        data = b"\n".join(lf(data).split(b"\n")[lines[0] - 1:lines[1]]) + b"\n"
    return data


def listed_files():
    with open(FILES, encoding="utf-8") as f:
        return [l.strip() for l in f if l.strip() and not l.startswith("#")]


def fetch(args):
    for e in entries():
        if e["name"] != args.fetch:
            continue
        data = raw(e["repository"], args.commit, e["file"])
        path = os.path.join(ROOT, e["copy"])
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "wb") as f:
            f.write(data)
        print("wrote %s; the line for the lock:" % e["copy"])
        print(" ".join((e["name"], e["repository"], args.commit, e["file"], text_sha256(data), e["copy"])))
        return
    print("no line named %s in the lock" % args.fetch)
    sys.exit(1)


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--online", action="store_true")
    parser.add_argument("--fetch")
    parser.add_argument("--commit")
    args = parser.parse_args()
    if args.fetch:
        if not args.commit:
            parser.error("--fetch needs --commit")
        fetch(args)
        return

    with open(README, encoding="utf-8") as f:
        readme = f.read()
    listed = listed_files()
    on_disk = []
    for base, _, names in os.walk(FOLDER):
        for n in names:
            on_disk.append(os.path.relpath(os.path.join(base, n), FOLDER).replace(os.sep, "/"))
    for rel in sorted(set(on_disk) - set(listed)):
        problem("licenses/%s is not in licenses/files.txt" % rel)
    for rel in sorted(set(listed) - set(on_disk)):
        problem("licenses/files.txt lists %s, which is not there" % rel)
    for rel in sorted(on_disk):
        if rel not in ("README.txt", "files.txt") and rel not in readme:
            problem("licenses/%s is not named in licenses/README.txt" % rel)

    locked = set()
    for e in entries():
        rel = e["copy"].split("assets/licenses/", 1)[-1]
        locked.add(rel)
        if e["commit"] == "-" or e["sha256"] == "-":
            problem("%s: not pinned yet (scripts/check-licence-copies.py --fetch %s --commit COMMIT)" % (e["name"], e["name"]))
            continue
        path = os.path.join(ROOT, e["copy"])
        if not os.path.isfile(path):
            problem("%s: %s is missing" % (e["name"], e["copy"]))
            continue
        with open(path, "rb") as f:
            got = text_sha256(f.read())
        if got != e["sha256"]:
            problem("%s: %s is not the upstream %s the lock pins" % (e["name"], rel, e["file"]))
        else:
            ok("%s: %s as upstream" % (e["name"], rel))
        if args.online:
            for ref, strict in ((e["commit"], True), ("HEAD", False)):
                try:
                    digest = text_sha256(raw(e["repository"], ref, e["file"]))
                except Exception as error:  # noqa: BLE001 - any failure is reported
                    problem("%s: cannot read %s at %s: %s" % (e["name"], e["file"], ref, error))
                    continue
                if digest == e["sha256"]:
                    ok("%s: %s at %s is the one pinned" % (e["name"], e["file"], ref[:12]))
                elif strict:
                    problem("%s: %s at the pinned commit is not the one pinned" % (e["name"], e["file"]))
                else:
                    problem("%s: %s upstream has changed since it was pinned: read it, then update the copy and the lock" % (e["name"], e["file"]))

    for rel, original in OWN.items():
        a = os.path.join(FOLDER, rel)
        b = os.path.join(ROOT, original)
        if not (os.path.isfile(a) and os.path.isfile(b)):
            problem("licenses/%s or %s is missing" % (rel, original))
            continue
        with open(a, "rb") as fa, open(b, "rb") as fb:
            if lf(fa.read()) != lf(fb.read()):
                problem("licenses/%s is not %s" % (rel, original))
            else:
                ok("licenses/%s is %s" % (rel, original))

    for rel in sorted(on_disk):
        if rel not in locked and rel not in OWN and rel not in WRITTEN:
            problem("licenses/%s is neither pinned in the lock nor one of the program's own files" % rel)

    if problems:
        print("\n%d problem(s)." % len(problems))
        sys.exit(1)
    print("\nEvery licence text agrees.")


if __name__ == "__main__":
    main()
