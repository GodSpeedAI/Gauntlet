#!/bin/sh
# child-planted.sh - planted-failure builder for SEA-Forge#173 (FIXTURE DATA).
# usage: child-planted.sh <prompt_file> <workspace> <result_path>
# Env: PLANTED_CASE (id from manifest.json), BASELINE_CHILD (path to the
# baseline gadget-task agent/child.sh), PLANTED_DIR (this directory).
# Runs the baseline child in the case's base mode, then (builder role only)
# replaces src/gadget.rs with the case's variant file. Never reads truth.
set -u
prompt="$1"; workspace="$2"; result="$3"
case_id="${PLANTED_CASE:?PLANTED_CASE required}"
dir="${PLANTED_DIR:?PLANTED_DIR required}"
spec=$(sed -n "s/.*\"id\": \"$case_id\", \"base\": \"\([a-z-]*\)\", \"variant\": \(null\|\"[^\"]*\"\).*/\1 \2/p" "$dir/manifest.json")
[ -n "$spec" ] || { echo "child-planted: unknown case $case_id" >&2; exit 2; }
base=${spec%% *}; variant=${spec#* }
GAUNTLET_BASELINE_MODE="$base" "${BASELINE_CHILD:?}" "$prompt" "$workspace" "$result"
rc=$?
role=$(sed -n 's/^ROLE: //p' "$prompt" | head -n 1)
if [ "$role" = builder ] && [ "$variant" != null ]; then
  v=$(printf '%s' "$variant" | tr -d '"')
  if ! mkdir -p "$workspace/src" || ! cp "$dir/variants/$v" "$workspace/src/gadget.rs"; then
    # The planted variant could not be installed: the baseline's completed
    # result no longer describes the workspace, so invalidate it and fail.
    rm -f "$result"
    echo "child-planted: could not install variant $v" >&2
    exit 1
  fi
fi
exit $rc
