#!/bin/sh
set -eu
dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
exec sh "$dir/run_benchmark.sh" mmbench "${1:-linux}" "${2:-5000} ${WORKERS:-8}" "5000 8"
