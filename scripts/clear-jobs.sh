#!/usr/bin/env bash
# Cancel Againpage's queued and running jobs, e.g. when a backlog is stuck.
# The engine's periodic sync re-indexes changed notes on its next pass.
#
#   ./scripts/clear-jobs.sh                  # all job types
#   ./scripts/clear-jobs.sh ingest           # only ingest (or cluster | generate)
#
# Talks to the engine's API. AGAINPAGE_URL defaults to http://127.0.0.1:8000;
# set AGAINPAGE_TOKEN when the engine asks for an access key.
set -euo pipefail

URL="${AGAINPAGE_URL:-http://127.0.0.1:8000}"
TYPES="${1:-ingest cluster generate}"
AUTH=()
[ -n "${AGAINPAGE_TOKEN:-}" ] && AUTH=(-H "Authorization: Bearer ${AGAINPAGE_TOKEN}")

for t in $TYPES; do
  case "$t" in ingest|cluster|generate) ;; *) echo "unknown job type: '$t' (use ingest | cluster | generate)" >&2; exit 1 ;; esac
  printf '%s: ' "$t"
  curl -fsS -X POST "${AUTH[@]+"${AUTH[@]}"}" "$URL/jobs/cancel?type=$t"
  echo
done
