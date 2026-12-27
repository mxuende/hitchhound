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
for d in ${1//,/ }; do
  echo "damage: $d"
  case "$d" in
    # filled in after the first honest run, see docs/ROUGH.md
    *) echo "unknown: $d"; exit 1 ;;
  esac
done
git diff --stat
