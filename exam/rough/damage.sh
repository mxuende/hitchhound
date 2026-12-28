#!/bin/bash
# Breaks the program on purpose, one fault per name, so that we see whether the checks notice. Only for a copy that is
# thrown away. Each fault must really change the source, otherwise this fails.
set -e
cd "$(dirname "$0")/../.."
PY=$(command -v python3 || command -v python)
swap() { # file, old text, new text
  "$PY" -c '
import sys
f, a, b = sys.argv[1:]
s = open(f, encoding="utf-8").read()
assert a in s, f + ": not there any more: " + a
open(f, "w", encoding="utf-8", newline="\n").write(s.replace(a, b, 1))' "$@"
}
W=crates/win/src
for d in ${1//,/ }; do
  echo "damage: $d"
  case "$d" in
    # recordings go on after the program has ended
    no-stop) swap $W/etw.rs 'impl Drop for Session {
    fn drop(&mut self) {
        stop(&self.name);' 'impl Drop for Session {
    fn drop(&mut self) {
        let _ = &self.name;' ;;
    # a recording left by a killed copy is in the way
    no-takeover) swap $W/etw.rs 'if rc == ALREADY_EXISTS {' 'if rc == ALREADY_EXISTS && name.is_empty() {' ;;
    # two copies run beside each other
    no-alone) swap $W/cli.rs 'if last_error() == ERROR_ALREADY_EXISTS {' 'if last_error() == u32::MAX {' ;;
    # no helpful words when Windows refuses
    no-message) swap $W/etw.rs '            5 => "' '            5 => "failed".into(), 6 => "'; swap $W/etw.rs '            1450 => "' '            1450 => "failed".into(), 1451 => "' ;;
    # an innocent is named every time
    wrong-name) swap $W/explain.rs 'let mut verdict = lagcam_core::explain_for(&l.r.trace, &stall, us);' 'let mut verdict = lagcam_core::explain_for(&l.r.trace, &stall, us);
    (verdict.culprit, verdict.sure) = (lagcam_core::model::Culprit::Program { name: "innocent.exe".into(), pid: 1 }, Sure::Likely);' ;;
    # names are cut after five letters
    short-name) swap $W/explain.rs 'let mut verdict = lagcam_core::explain_for(&l.r.trace, &stall, us);' 'let mut verdict = lagcam_core::explain_for(&l.r.trace, &stall, us);
    if let lagcam_core::model::Culprit::Program { name, .. } = &mut verdict.culprit { *name = name.chars().take(5).collect(); }' ;;
    # every look keeps some memory, a handle and a thread
    leak) swap $W/hub.rs 'self.hub.s.busy.store(true, Relaxed);' 'self.hub.s.busy.store(true, Relaxed);
        std::mem::forget((new_event(), vec![1u8; 100_000]));
        std::thread::spawn(|| std::thread::sleep(std::time::Duration::from_secs(100_000)));' ;;
    # one handle is lost at every pause and at every switch of the user
    lose-handles) swap $W/hub.rs 'self.s.paused.store(on, Relaxed);' 'self.s.paused.store(on, Relaxed);
        std::mem::forget(new_event());'
        swap $W/hub.rs 'self.s.switched.store(away, Relaxed);' 'self.s.switched.store(away, Relaxed);
        std::mem::forget(new_event());' ;;
    # recordings are never deleted
    keep-files) swap $W/setup.rs 'let _ = std::fs::remove_file(f.path());
        }
    }
    std::fs::remove_dir(p)' '}
    }
    std::fs::remove_dir(p)' ;;
    # the verdict comes late
    slow) swap $W/cli.rs 'let known = tables::known(until); // first' 'std::thread::sleep(std::time::Duration::from_secs(3)); let known = tables::known(until); // first' ;;
    # a full disk is a reason to give up
    crash-when-full) swap $W/setup.rs 'Err(format!("the system disk is full' 'if before < u64::MAX { panic!("the disk is full") }
        Err(format!("the system disk is full' ;;
    # it writes its recording without looking how much room there is
    greedy) swap $W/setup.rs 'if before >= self.bytes + SPARE {' 'if before < u64::MAX {' ;;
    # nobody cleans up after a program that was killed in the middle of a freeze
    no-guard) swap $W/closer.rs 'if n > 0 {' 'if n < 99 {' ;;
    # who cleans up also stops the recording of the program that was started in the meantime
    old-guard) swap $W/closer.rs 'if m.is_null() {' 'std::thread::sleep(STEP * 6);
        if m.is_null() || !names.is_empty() {' ;;
    # the icon does not come back after Explorer was restarted
    no-icon) swap $W/tray.rs 'if msg == t => icon(hwnd, NIM_ADD)' 'if msg == t && t == 0 => icon(hwnd, NIM_ADD)' ;;
    # holes in a recording are ignored
    blind) swap $W/explain.rs 'if !covered {' 'if !covered && a.pid == u32::MAX {'; swap crates/core/src/lib.rs 'if lost > 0.001 || lost > 0.0 && torn > 0 || torn >= 3 || !covered ||' 'if' ;;
    *) echo "unknown: $d"; exit 1 ;;
  esac
done
git diff --stat || true
