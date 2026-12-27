#!/usr/bin/env python3
"""Write NOTICES: the licence texts of everything built into Mail, for the package.

  scripts/notices.py <target triple> <features> > NOTICES

MIT, BSD, Apache-2.0 and the like ask that their copyright and licence texts travel with the program. This asks
Cargo which crates go into `meo-mail` for that target and features, and copies each crate's own licence and
notice files (LICENSE*, COPYING*, NOTICE*, COPYRIGHT*, AUTHORS*), as cargo-about would. A crate that ships no
licence file is listed with its licence expression and flagged, so it can be looked at by hand. Mail's own
licence (AGPL-3.0), Slint's (GPL-3.0) and the fonts' (OFL) come first.
"""
import json, os, re, subprocess, sys

root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
target, features = sys.argv[1], sys.argv[2]
# The commit this build is made from, named in NOTICES: MEO_MAIL_COMMIT (a build copy without .git), else git.
commit = os.environ.get("MEO_MAIL_COMMIT") or subprocess.run(
    ["git", "-C", root, "rev-parse", "HEAD"], capture_output=True, text=True).stdout.strip()
if len(commit) != 40:
    sys.exit("notices.py: unknown commit; set MEO_MAIL_COMMIT to the full commit hash")
if not os.environ.get("MEO_MAIL_COMMIT") and subprocess.run(
        ["git", "-C", root, "status", "--porcelain", "--untracked-files=no"], capture_output=True, text=True).stdout:
    commit += " with changes not yet committed (a test build)"
meta = json.loads(subprocess.run(
    ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", target,
     "--manifest-path", os.path.join(root, "app", "Cargo.toml"), "--no-default-features", "--features", features],
    check=True, capture_output=True, text=True, cwd=root).stdout)
packages = {p["id"]: p for p in meta["packages"]}
nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
app = next(p["id"] for p in meta["packages"] if p["name"] == "meo-mail")

# Normal dependencies only: build scripts and proc macros run on the build machine and are not in the program.
seen, todo = set(), [app]
while todo:
    pid = todo.pop()
    if pid in seen:
        continue
    seen.add(pid)
    for dep in nodes[pid]["deps"]:
        if any(k["kind"] is None for k in dep["dep_kinds"]):
            if packages[dep["pkg"]].get("targets") and all("proc-macro" in t["kind"] for t in packages[dep["pkg"]]["targets"]):
                continue
            todo.append(dep["pkg"])

LICENCE_FILE = re.compile(r"^(LICEN[CS]E|COPYING|NOTICE|COPYRIGHT|AUTHORS|UNLICENSE)", re.I)
out = sys.stdout
line = "=" * 78 + "\n"
out.write("NOTICES of Mail (meo-mail) for MeoOS\n\n"
          "Mail's own code: Copyright 2026 Pixalab Team.\n"
          "Mail is free software under the GNU Affero General Public License, version 3 (AGPL-3.0-only).\n"
          "Its complete source, including the Flectar Mail core it is based on, is at\n"
          f"https://github.com/tuanvu0995/meo-mail. This build is commit {commit}.\n"
          "Mail is based on Flectar Mail; it is not made or supported by Flectar. Mail changes the Flectar Mail\n"
          "core: the changes are the patches in patches/ of that source, described in patches/README.md.\n\n"
          "This file holds the licences of Mail and of every part built into it.\n\n")
for title, path in [("Mail: GNU Affero General Public License, version 3", "LICENSE"),
                    ("Slint (GPL-3.0-only, under which Mail uses it)", "upstream/LICENSES/GPL-3.0-only.txt"),
                    ("JetBrains Mono font: SIL Open Font License 1.1", "app/fonts/OFL.txt")]:
    out.write(line + title + "\n" + line + "\n")
    with open(os.path.join(root, path), encoding="utf-8") as f:
        out.write(f.read().rstrip() + "\n\n")

missing = []
for pid in sorted(seen - {app}, key=lambda i: (packages[i]["name"], packages[i]["version"])):
    p = packages[pid]
    folder = os.path.dirname(p["manifest_path"])
    files = sorted(f for f in os.listdir(folder) if LICENCE_FILE.match(f) and os.path.isfile(os.path.join(folder, f)))
    if p.get("license_file"):
        lf = os.path.normpath(os.path.join(folder, p["license_file"]))
        if os.path.isfile(lf) and os.path.basename(lf) not in files:
            files.append(os.path.relpath(lf, folder))
    out.write(line + f'{p["name"]} {p["version"]} ({p.get("license") or "see below"})\n')
    if p.get("repository"):
        out.write(p["repository"] + "\n")
    out.write(line + "\n")
    if not files:
        missing.append(f'{p["name"]} {p["version"]}')
        out.write(f'This crate ships no licence file; its licence is {p.get("license")}.\n\n')
    for name in files:
        with open(os.path.join(folder, name), encoding="utf-8", errors="replace") as f:
            out.write(f"--- {name}\n\n" + f.read().rstrip() + "\n\n")
print(f"notices: {len(seen) - 1} crates, {len(missing)} without a licence file: {', '.join(missing)}", file=sys.stderr)
