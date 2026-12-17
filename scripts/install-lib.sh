# The parts of scripts/install.sh (docs/specs/install.md), sourced by it and never run alone. The functions read the variables that
# install.sh sets: root, unit, unitdir, bindir, lockfile, state, marker, port, cfg, force, id, rel, was_running, was_enabled.

say() { echo "$*"; }
die() { echo "refused: $*" >&2; exit 1; }

# ------------------------------------------------------------------------------------------------------ the test hook (section 7)
# KAGENT_INSTALL_TEST_STOP=N stops the run at its N-th changing step: kill -9, SIGINT or a failing step (KAGENT_INSTALL_TEST_HOW = kill,
# int or fail). It counts only when the systemctl on PATH is the stand-in of scripts/test-install-lib.sh; with any other it does nothing.
hook_on=0; hook_n=0
if [ -n "${KAGENT_INSTALL_TEST_STOP:-}" ]; then
  hook_sctl="$(command -v systemctl 2>/dev/null)" && [ -f "$hook_sctl" ] && grep -qx '# kagent-install test stand-in' "$hook_sctl" && hook_on=1
fi
point() {
  [ "$hook_on" = 1 ] || return 0
  hook_n=$((hook_n + 1))
  printf 'point %s %s\n' "$hook_n" "$1" >> "${KAGENT_INSTALL_TEST_LOG:-/dev/null}"
  [ "$hook_n" = "$KAGENT_INSTALL_TEST_STOP" ] || return 0
  case "${KAGENT_INSTALL_TEST_HOW:-kill}" in
    kill) kill -KILL "$$" ;;
    int) kill -INT "$$" ;;
    *) echo "test: the step $hook_n ($1) fails" >&2; return 1 ;;
  esac
}

sctl() { systemctl --user "$@" 9>&-; }  # the lock (fd 9) is not handed on to what systemctl starts
running() { sctl is-active --quiet kagentd.service 2>/dev/null; }
enabled() { sctl is-enabled --quiet kagentd.service 2>/dev/null; }
ours() { [ -L "$1" ] && case "$(readlink -- "$1")" in "$root"/*) true ;; *) false ;; esac; }
value() { if [ -f "$state" ]; then sed -n "s/^$1=//p" "$state" | head -1; fi; }
rel_ok() { [[ "$1" =~ ^[0-9a-f]{12}$ ]]; }

# ------------------------------------------------------------------------------------------------------ guarded remove, move, write
# Every rm, mv and write of this script goes through these. A path is accepted only inside one of the places of this install, and only
# when the REAL path of its folder is where the text says (a link on the way, inside a release or anywhere below a place, is refused).
places() { printf '%s\n' "$root" "${unitdir%/}" "${bindir%/}" "$(dirname "$lockfile")" "$HOME/.local/share/applications" "$HOME/.local/share/icons/hicolor/512x512/apps" "$HOME/.local/share/krunner/dbusplugins"; }
allowed() {
  local p="$1" dir rd b rb
  case "$p" in ""|*"/../"*|*/..|*"/./"*|*/.|*//*|*$'\n'*) return 1 ;; esac
  dir="${p%/*}"
  rd="$(realpath -e -- "$dir" 2>/dev/null)" || return 1
  while IFS= read -r b; do
    case "$p" in "$b"/?*) ;; *) continue ;; esac
    rb="$(realpath -e -- "$b" 2>/dev/null)" || continue
    if [ "$rd" = "$rb${dir#"$b"}" ]; then return 0; fi
  done < <(places)
  return 1
}
rmf() {
  local p
  for p in "$@"; do
    if [ ! -e "$p" ] && [ ! -L "$p" ]; then continue; fi
    allowed "$p" || die "internal: will not remove $p (outside the places of this install, or reached through a link)"
    if [ -d "$p" ] && [ ! -L "$p" ]; then die "internal: $p is a folder"; fi
    rm -f -- "$p" || return 1
  done
}
mvf() { # a file or a link over a file or a link (never into a folder)
  allowed "$1" && allowed "$2" || die "internal: will not move $1 to $2"
  if [ -d "$2" ] && [ ! -L "$2" ]; then die "internal: $2 is a folder"; fi
  mv -fT -- "$1" "$2"
}
mvdir() { # a folder of this install to a name that is free
  allowed "$1" && allowed "$2" && [ -d "$1" ] && [ ! -L "$1" ] && [ ! -e "$2" ] && [ ! -L "$2" ] || die "internal: will not move the folder $1 to $2"
  mv -T -- "$1" "$2"
}
rmd() { allowed "$1" && [ ! -L "$1" ] || die "internal: will not remove $1"; rmdir -- "$1"; }
rm_tree() { # a copy of a cut-off run, or a release folder of this script without its list: whole (rm -r follows no link inside)
  case "$1" in "$root"/releases/.stage-[0-9a-f]*|"$root"/releases/[0-9a-f]*) ;; *) die "internal: will not remove the folder $1" ;; esac
  allowed "$1" && [ -d "$1" ] && [ ! -L "$1" ] || die "internal: will not remove $1"
  rm -rf --one-file-system -- "$1"
}
# Files the script relies on later are written beside their place and moved into it: a kill leaves the old file or the new one.
put() { allowed "$1" || die "internal: will not write $1"; rmf "$1.kagent-new" || return 1; cat > "$1.kagent-new" || return 1; mvf "$1.kagent-new" "$1"; }
cp_put() { allowed "$2" || die "internal: will not write $2"; rmf "$2.kagent-new" || return 1; cp -p -- "$1" "$2.kagent-new" || return 1; mvf "$2.kagent-new" "$2"; }
ln_put() { allowed "$2" || die "internal: will not write $2"; rmf "$2.kagent-new" || return 1; ln -s -- "$1" "$2.kagent-new" || return 1; mvf "$2.kagent-new" "$2"; }

# mkd DIR: make the folder and every missing parent, and remember which ones were new, so that a failure can take them away again.
mkd() {
  local d="$1" missing=()
  while [ ! -d "$d" ] && [ "$d" != / ]; do missing=("$d" "${missing[@]}"); d="$(dirname "$d")"; done
  if [ "${#missing[@]}" -gt 0 ]; then mkdir -p -- "${missing[${#missing[@]}-1]}"; made_dirs+=("${missing[@]}"); fi
}

# ------------------------------------------------------------------------------------------------------ the owner's paths and the records
# The paths a switch or the menu script can change. A record (`.txn` during a switch, `original` after the first good one) holds, for
# each, a copy (`.file`, mode and times kept), the target of a link (`.link`) or that there was none (`.none`); the state file the same
# way; and whether the service was running and enabled (`flags`). A record is made in `.txn.new` and becomes `.txn` by one rename.
labels="unit bin-kagentd bin-kagent bin-kagent-window app-kagent app-kagent-talk app-kagent-window icon-kagent runner-kagent"
path_of() {
  local a="$HOME/.local/share/applications"
  case "$1" in
    unit) echo "$unit" ;; bin-kagentd) echo "$bindir/kagentd" ;; bin-kagent) echo "$bindir/kagent" ;; bin-kagent-window) echo "$bindir/kagent-window" ;;
    app-kagent) echo "$a/kagent.desktop" ;; app-kagent-talk) echo "$a/kagent-talk.desktop" ;; app-kagent-window) echo "$a/kagent-window.desktop" ;;
    icon-kagent) echo "$HOME/.local/share/icons/hicolor/512x512/apps/kagent.png" ;; runner-kagent) echo "$HOME/.local/share/krunner/dbusplugins/kagent.desktop" ;;
  esac
}
check_paths() { local l p; for l in $labels; do p="$(path_of "$l")"; if [ -e "$p" ] && [ ! -L "$p" ] && [ ! -f "$p" ]; then die "$p is neither a file nor a link: move it away, then run again"; fi; done; }
snap_into() {
  local d="$1" l p
  for l in $labels; do
    p="$(path_of "$l")"
    if [ -L "$p" ]; then readlink -- "$p" > "$d/$l.link"; elif [ -f "$p" ]; then cp -p -- "$p" "$d/$l.file"; else : > "$d/$l.none"; fi
  done
  if [ -f "$state" ]; then cp -p -- "$state" "$d/state.file"; else : > "$d/state.none"; fi
  printf 'active=%s\nenabled=%s\n' "$was_running" "$was_enabled" > "$d/flags"
}
record_ok() { local d="$1" l; [ -f "$d/flags" ] || return 1; for l in $labels state; do [ -f "$d/$l.file" ] || [ -f "$d/$l.link" ] || [ -f "$d/$l.none" ] || return 1; done; }
flag_of() { sed -n "s/^$2=//p" "$1/flags" | head -1; }
drop_record() { # its own files, then the folder; anything else in it stays and is said
  local d="$1" l
  if [ ! -d "$d" ]; then return 0; fi
  for l in $labels state; do rmf "$d/$l.file" "$d/$l.link" "$d/$l.none" "$d/$l.wrote-file" "$d/$l.wrote-link" "$d/$l.wrote-none"; done
  rmf "$d/flags"
  rmd "$d" 2>/dev/null || say "left in place (not made by this install): $d"
}
# What the script wrote at a path is noted before it writes it (`<label>.wrote-file`, `.wrote-link`, `.wrote-none`): in the switch's
# record while it runs, in `<root>/wrote` once it is done (and for the menu entries, after the menu script ran).
note_link() { rmf "$1/$2.wrote-file" "$1/$2.wrote-none" || return 1; put "$1/$2.wrote-link" < <(printf '%s\n' "$3"); }
note_file() { rmf "$1/$2.wrote-link" "$1/$2.wrote-none" || return 1; cp_put "$3" "$1/$2.wrote-file"; }
note_now() { # note_now DIR LABEL: what is at the path now
  local p; p="$(path_of "$2")"
  if [ -L "$p" ]; then note_link "$1" "$2" "$(readlink -- "$p")"
  elif [ -f "$p" ]; then note_file "$1" "$2" "$p"
  else rmf "$1/$2.wrote-file" "$1/$2.wrote-link" || return 1; put "$1/$2.wrote-none" < /dev/null; fi
}
save_wrote() { # the notes of the switch's record become the notes of the install
  local l v
  mkdir -p -- "$root/wrote" || return 1
  for l in $labels; do for v in file link none; do
    if [ -f "$root/.txn/$l.wrote-$v" ]; then rmf "$root/wrote/$l.wrote-file" "$root/wrote/$l.wrote-link" "$root/wrote/$l.wrote-none" || return 1; cp_put "$root/.txn/$l.wrote-$v" "$root/wrote/$l.wrote-$v" || return 1; fi
  done; done
}
drop_wrote() { local l; if [ -d "$root/wrote" ]; then for l in $labels; do rmf "$root/wrote/$l.wrote-file" "$root/wrote/$l.wrote-link" "$root/wrote/$l.wrote-none"; done; rmd "$root/wrote" 2>/dev/null || say "left in place: $root/wrote"; fi; }
# rewritten_by_kagentd WROTE NOW: kagentd rewrites ExecStart at its start (startup.rs apply_autostart): only that line differs, and it
# starts kagentd of a release of this install.
rewritten_by_kagentd() {
  local line hex
  line="$(grep '^ExecStart=' "$2" | head -1)"
  case "$line" in "ExecStart=$root/releases/"*) ;; *) return 1 ;; esac
  hex="${line#"ExecStart=$root/releases/"}"; hex="${hex%%/*}"
  rel_ok "$hex" || return 1
  case "${line#"ExecStart=$root/releases/$hex"}" in /bin/kagentd|"/bin/kagentd "*) ;; *) return 1 ;; esac
  [ "$(grep -v '^ExecStart=' "$1")" = "$(grep -v '^ExecStart=' "$2")" ]
}
wrote_by() { # wrote_by DIR LABEL: the path is what DIR's note says the script wrote
  local d="$1" l="$2" p; p="$(path_of "$l")"
  if [ -f "$d/$l.wrote-link" ]; then [ -L "$p" ] && [ "$(readlink -- "$p")" = "$(cat "$d/$l.wrote-link")" ]; return; fi
  if [ -f "$d/$l.wrote-file" ]; then
    [ -f "$p" ] && [ ! -L "$p" ] || return 1
    if cmp -s -- "$d/$l.wrote-file" "$p"; then return 0; fi
    [ "$l" = unit ] && rewritten_by_kagentd "$d/$l.wrote-file" "$p"; return
  fi
  return 1
}
script_wrote() { wrote_by "$1" "$2" || wrote_by "$root/wrote" "$2"; }
as_recorded() { # the path's content is the record's (times aside)
  local d="$1" l="$2" p; p="$(path_of "$l")"
  if [ -f "$d/$l.file" ]; then [ -f "$p" ] && [ ! -L "$p" ] && cmp -s -- "$d/$l.file" "$p"
  elif [ -f "$d/$l.link" ]; then [ -L "$p" ] && [ "$(readlink -- "$p")" = "$(cat "$d/$l.link")" ]
  else [ ! -e "$p" ] && [ ! -L "$p" ]; fi
}
# keep_if_yours RECORD LABEL: before the path is replaced or removed, what is there is copied beside it when it is neither the record's
# nor what the script wrote: `<name>.kagent-yours` (a number added when that is taken; systemd loads no such name), said in one line.
keep_if_yours() {
  local d="$1" l="$2" p n i=1 c; p="$(path_of "$l")"
  if [ ! -e "$p" ] && [ ! -L "$p" ]; then return 0; fi
  if as_recorded "$d" "$l" || script_wrote "$d" "$l"; then return 0; fi
  for c in "$p".kagent-yours*; do # a re-run after a kill does not copy the same thing twice
    if [ -L "$p" ] && [ -L "$c" ] && [ "$(readlink -- "$c")" = "$(readlink -- "$p")" ]; then return 0; fi
    if [ -f "$p" ] && [ ! -L "$p" ] && [ -f "$c" ] && [ ! -L "$c" ] && cmp -s -- "$c" "$p"; then return 0; fi
  done
  n="$p.kagent-yours"
  while [ -e "$n" ] || [ -L "$n" ]; do n="$p.kagent-yours.$i"; i=$((i + 1)); done
  allowed "$n" || die "internal: will not write $n"
  cp -P -p -- "$p" "$n" || return 1
  say "kept your version beside: $n (it changed after the script wrote $p)"
}
restore_path() { # restore_path RECORD LABEL
  local d="$1" l="$2" p t; p="$(path_of "$l")"
  if [ -f "$d/$l.file" ]; then
    if [ -f "$p" ] && [ ! -L "$p" ] && cmp -s -- "$d/$l.file" "$p" && [ "$(stat -c %a.%Y -- "$p")" = "$(stat -c %a.%Y -- "$d/$l.file")" ]; then return 0; fi
    keep_if_yours "$d" "$l" || return 1
    mkdir -p -- "$(dirname "$p")" || return 1
    cp_put "$d/$l.file" "$p"
  elif [ -f "$d/$l.link" ]; then
    t="$(cat "$d/$l.link")"
    if [ -L "$p" ] && [ "$(readlink -- "$p")" = "$t" ]; then return 0; fi
    keep_if_yours "$d" "$l" || return 1
    ln_put "$t" "$p"
  elif [ -f "$d/$l.none" ]; then
    if [ ! -e "$p" ] && [ ! -L "$p" ]; then return 0; fi
    case "$l" in
      bin-*) if ! ours "$p"; then say "left in place (not a link of this install): $p"; return 0; fi ;;
      app-*|icon-*|runner-*) if ! script_wrote "$d" "$l"; then say "left in place (it was not there before and the script did not write it): $p"; return 0; fi ;;
    esac
    keep_if_yours "$d" "$l" || return 1
    rmf "$p"
  else
    return 1
  fi
}
try() { # try WORDS COMMAND...: a step of putting back that may fail; the caller's `ok` becomes 0 when it does
  local w="$1"; shift
  if point "$w" && "$@"; then return 0; fi
  ok=0; say "could not: $w"
}
# put_back RECORD [NOSTART]: the owner's paths, the state and the service as RECORD holds them. Every step is done again on a re-run, so
# a kill in the middle is finished by the next run. 0 when all of it is back.
put_back() {
  local d="$1" nostart="${2:-0}" l ok=1 active enabled none=0
  active="$(flag_of "$d" active)"; enabled="$(flag_of "$d" enabled)"; if [ -f "$d/unit.none" ]; then none=1; fi
  if [ "$active" != 1 ] || [ "$nostart" = 1 ] || [ "$none" = 1 ]; then if running; then try "stop kagentd.service" sctl stop kagentd.service; fi; fi
  if [ "$none" = 1 ] && [ -f "$unit" ]; then try "disable kagentd.service" sctl disable kagentd.service; fi
  for l in $labels; do try "put back $(path_of "$l")" restore_path "$d" "$l"; done
  if [ -f "$d/state.file" ]; then try "put back $state" cp_put "$d/state.file" "$state"; else try "remove $state" rmf "$state"; fi
  try "systemctl --user daemon-reload" sctl daemon-reload
  if [ "$none" = 0 ]; then
    if [ "$enabled" = 1 ] && [ "$nostart" = 0 ]; then try "enable kagentd.service" sctl enable kagentd.service; else try "disable kagentd.service" sctl disable kagentd.service; fi
    if [ "$active" = 1 ] && [ "$nostart" = 0 ]; then try "restart kagentd.service" sctl restart kagentd.service; fi
  fi
  [ "$ok" = 1 ]
}

# ------------------------------------------------------------------------------------------------------ the unit
# The owner's ExecStart keeps its prefix and its arguments; only the program moves. What cannot be kept exactly is refused.
check_unit() {
  local n line v re='^([-@:+!]*)([^[:space:]"\\]+)([[:space:]].*)?$'
  exec_pre=""; exec_rest=" serve"
  if [ -L "$unit" ]; then die "$unit is a symlink: the script will not write through it. Make it a plain file, then run again."; fi
  if [ -e "$unit" ]; then
    [ -f "$unit" ] || die "$unit is not a file"
    if grep -q '\\$' "$unit"; then die "$unit has a line continued with a backslash: the script cannot keep such a line exactly. Join it by hand, then run again."; fi
    n="$(awk '/^[[:space:]]*ExecStart[[:space:]]*=/ { c++ } END { print c + 0 }' "$unit")"
    [ "$n" = 1 ] || die "$unit does not have exactly one ExecStart= line ($n): edit it by hand"
    if grep -Eq '^[[:space:]]+(ExecStart|WorkingDirectory)|^(ExecStart|WorkingDirectory)[[:space:]]+=' "$unit"; then die "$unit writes ExecStart or WorkingDirectory with spaces around it: write it as ExecStart=..., then run again"; fi
    line="$(grep '^ExecStart=' "$unit")"; v="${line#ExecStart=}"
    case "$v" in *"'"*) die "$unit: ExecStart= holds a quote: the script cannot keep it exactly. Edit it by hand." ;; esac
    [[ "$v" =~ $re ]] || die "$unit: ExecStart= is empty or quoted ($v): the script cannot keep it exactly. Edit it by hand."
    exec_pre="${BASH_REMATCH[1]}"; exec_rest="${BASH_REMATCH[3]}"
    [ "$(basename -- "${BASH_REMATCH[2]}")" = kagentd ] || die "$unit starts ${BASH_REMATCH[2]}, not kagentd: the script will not replace another program"
  fi
  if [ -d "$unit.d" ] && grep -Eqs '^[[:space:]]*(ExecStart|WorkingDirectory)[[:space:]]*=' "$unit.d"/*.conf; then die "a drop-in in $unit.d sets ExecStart= or WorkingDirectory=: it would override the switch. Remove that line first."; fi
}
unit_text() {
  local line
  if [ -f "$unit" ]; then
    while IFS= read -r line || [ -n "$line" ]; do
      case "$line" in
        ExecStart=*) printf 'ExecStart=%s%s/bin/kagentd%s\n' "$exec_pre" "$rel" "$exec_rest" ;;
        WorkingDirectory=*) printf 'WorkingDirectory=%s\n' "$rel" ;;
        *) printf '%s\n' "$line" ;;
      esac
    done < "$unit"
  else
    cat <<UNIT
# Managed by kagentd (settings.startup.autostart). The ExecStart and WorkingDirectory lines follow the binary; the rest is yours.
[Unit]
Description=KAgent system agent daemon
After=graphical-session.target pipewire.service
PartOf=graphical-session.target

[Service]
WorkingDirectory=$rel
ExecStart=$rel/bin/kagentd serve
Restart=on-failure
RestartSec=3
MemoryHigh=1G
MemoryMax=4G
CPUWeight=80
TasksMax=4096

[Install]
WantedBy=graphical-session.target
UNIT
  fi
}
# The program a saved unit starts (the owner's original), or nothing.
program_of() { sed -n 's/^ExecStart=[-@:+!]*\([^[:space:]]*\).*/\1/p' "$1" | head -1; }

# ------------------------------------------------------------------------------------------------------ releases and their lists
# The list of a release: one line per file or folder ("F path" or "D path"), written BEFORE the release is moved into place. It is
# the only thing that is removed of a release; a file that is not on it, or reached through a link, stays and is said.
in_use() {
  local n
  if grep -qs -- "/releases/$1/" "$unit"; then return 0; fi
  for n in kagentd kagent kagent-window; do case "$(readlink -- "$bindir/$n" 2>/dev/null)" in "$root/releases/$1/"*) return 0 ;; esac; done
  return 1
}
remove_release() {
  local id="$1" d="$root/releases/$1" l="$root/manifest/$1.list" kind p
  rel_ok "$id" || die "internal: $id is not a release name"
  if in_use "$id"; then say "release $id is in use (the unit or a link names it): kept"; return 0; fi
  if [ ! -f "$l" ]; then say "release $id has no list: $d is left for you to look at"; return 0; fi
  while read -r kind p; do
    case "$p" in ""|/*|*..*) die "internal: bad path in $l: $p" ;; esac
    if [ "$kind" = F ] && { [ -e "$d/$p" ] || [ -L "$d/$p" ]; }; then
      if allowed "$d/$p"; then rmf "$d/$p"; else say "left in place (it goes through a link): $d/$p"; fi
    fi
  done < "$l"
  while read -r kind p; do
    if [ -L "$d/$p" ]; then say "left in place (a link where the list has a folder, so it goes through a link): $d/$p"
    elif [ -d "$d/$p" ]; then if allowed "$d/$p"; then rmd "$d/$p" 2>/dev/null || say "left in place (not made by this install): $d/$p"; else say "left in place (it goes through a link): $d/$p"; fi; fi
  done < <(grep '^D ' "$l" | sort -r)
  if [ -d "$d" ] && [ -n "$(ls -A "$d")" ]; then say "left in place (not made by this install): $d"; return 0; fi
  if [ -d "$d" ]; then rmd "$d"; fi
  rmf "$l"
}
tree_sum() { if [ -d "$1" ]; then (cd "$1" && find . -type f -print0 | sort -z | xargs -0 -r sha256sum) | sha256sum | cut -d' ' -f1; else echo none; fi; }
file_sum() { if [ -f "$1" ]; then sha256sum "$1" | cut -d' ' -f1; else echo none; fi; }
# One number for what a release holds: the programs, the web files, the skills, the agent skill (and the window program when given).
content_of() { { echo "kagentd $(file_sum "$1")"; echo "kagent $(file_sum "$2")"; echo "web $(tree_sum "$3")"; echo "skills $(tree_sum "$4")"; echo "skill $(file_sum "$5")"; echo "window $(file_sum "${6:-/nonexistent}")"; } | sha256sum | cut -d' ' -f1; }
make_list() { (cd "$1" && find . -mindepth 1 \( -type d -printf 'D %P\n' -o -printf 'F %P\n' \) | sort); }

# ------------------------------------------------------------------------------------------------------ the daemon, asked
# python3 -I reads KAgent's answers as JSON (never a pattern over text). The token is read from its file by python, never printed and
# on no command line. The answer is one line: idle, busy <what>, unknown <why>, or (mode commit) the daemon's commit.
ask_py=$(cat <<'PY'
import json, re, sys, urllib.error, urllib.parse, urllib.request
mode, port, tokfile = sys.argv[1], sys.argv[2], sys.argv[3]
class Unknown(Exception): pass
class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *a, **k): return None  # a redirect is an answer that cannot be read: the token is not sent on
opener = urllib.request.build_opener(urllib.request.ProxyHandler({}), NoRedirect)  # straight to 127.0.0.1, whatever http_proxy says
def get(path, missing_ok=False):
    req = urllib.request.Request("http://127.0.0.1:%s%s" % (port, path), headers={"Authorization": "Bearer " + tok})
    try:
        with opener.open(req, timeout=3) as r:
            return json.loads(r.read(8000000))
    except urllib.error.HTTPError as e:
        if e.code == 404 and missing_ok: return None
        raise Unknown("%s answered %d" % (path, e.code))
def items(obj, key):
    v = obj.get(key) if isinstance(obj, dict) else None
    if not isinstance(v, list): raise Unknown("no list %s in the answer" % key)
    return [x for x in v if isinstance(x, dict)]
try:
    try: tok = open(tokfile).read().strip()
    except OSError: raise Unknown("no token")
    if not tok: raise Unknown("no token")
    st = get("/api/state")
    if not isinstance(st, dict): raise Unknown("/api/state is not an object")
    if mode == "commit":
        c = st.get("buildCommit")
        print(c if isinstance(c, str) and re.fullmatch(r"[0-9a-f]{12}", c) else ""); sys.exit(0)
    if not isinstance(st.get("running"), list) or not isinstance(st.get("pendingApprovals"), list): raise Unknown("/api/state has no running or pendingApprovals")
    if st["running"]: print("busy a turn is running"); sys.exit(0)
    if st["pendingApprovals"]: print("busy an approval is open"); sys.exit(0)
    runs = get("/api/runs", True)
    if runs is not None:
        n = sum(1 for r in items(runs, "runs") if r.get("state") in ("planning", "working"))
        if n: print("busy %d workflow run(s) are working (a build is one)" % n); sys.exit(0)
    sq = get("/api/self-queue", True)
    if isinstance(sq, dict) and sq.get("running") is True: print("busy the self queue is running"); sys.exit(0)
    tk = get("/api/tickets", True)
    if tk is not None:
        keys = [t["key"] for t in items(tk, "tickets") if isinstance(t.get("key"), str) and t.get("kind")]
        if len(keys) > 500: raise Unknown("more than 500 tickets with a kind, the desk was not asked")
        for k in keys:
            v = get("/api/tickets/%s/desk" % urllib.parse.quote(k, safe=""), True)
            if isinstance(v, dict) and v.get("phase") == "planning":
                print("busy the desk is making the plan of %s" % re.sub(r"[^A-Za-z0-9_-]", "", k)[:40]); sys.exit(0)
    print("idle")
except Unknown as e:
    print("unknown %s" % e)
except Exception as e:
    print("unknown %s" % type(e).__name__)
PY
)
ask() { # ask MODE: one line of the helper above, or "unknown ..." when it cannot run. The token goes out only to the unit's own process.
  local v
  if ! unit_holds_port; then echo "unknown the process on port $port is not the one of kagentd.service, so it was not sent the token"; return 0; fi
  if ! command -v python3 >/dev/null 2>&1; then echo "unknown python3 is not installed (it reads KAgent's answers)"; return 0; fi
  if v="$(python3 -I -c "$ask_py" "$1" "$port" "$cfg/token" 2>/dev/null)"; then echo "$v"; else echo "unknown the answer could not be read"; fi
}
holds_port() { # does process $1 listen on $port?
  local hex inodes i fd; hex="$(printf '%04X' "$port")"
  inodes="$(awk -v p=":$hex" '$2 ~ p"$" && $4 == "0A" { print $10 }' /proc/net/tcp /proc/net/tcp6 2>/dev/null)"
  for i in $inodes; do for fd in /proc/"$1"/fd/*; do if [ "$(readlink "$fd" 2>/dev/null)" = "socket:[$i]" ]; then return 0; fi; done; done
  return 1
}
unit_holds_port() { # the process of the unit (MainPID) listens on the port
  local pid
  pid="$(sctl show -p MainPID --value kagentd.service 2>/dev/null)" || return 1
  case "$pid" in ""|0|*[!0-9]*) return 1 ;; esac
  holds_port "$pid"
}
# "answers" means: the process of the unit holds the port and the daemon reports the commit of this release.
answers() { [ "$(ask commit)" = "$id" ]; }
wait_for_answer() { local i; for i in $(seq 1 "$wait_s"); do if answers; then return 0; fi; sleep 1; done; return 1; }
idle_check() { # idle_check WHAT: refuse while KAgent works; when it cannot be asked, --force
  local v; v="$(ask idle)"
  case "$v" in
    idle) say "KAgent says it is idle (no turn, approval, workflow run, desk plan or self-queue run)." ;;
    busy\ *) die "KAgent is busy: ${v#busy }. $1 Try again when it is idle." ;;
    *) if [ "$force" = 1 ]; then say "KAgent could not be asked whether it is idle (${v#unknown }); --force was given, going on."
       else die "KAgent could not be asked whether it is idle (${v#unknown }; no token, no answer or no daemon on port $port). Look at it yourself, then run again with --force."; fi ;;
  esac
}
