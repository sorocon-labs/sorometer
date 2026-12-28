#!/usr/bin/env bash
set -euo pipefail

# Emit GitHub Actions workflow commands for sorometer findings in a log file.
log_file="${1:?usage: annotate.sh <log-file>}"

while IFS= read -r line || [ -n "$line" ]; do
  case "$line" in
    "- FAIL: "*)
      level=error
      msg=${line#"- FAIL: "}
      ;;
    "- warning: "*)
      level=warning
      msg=${line#"- warning: "}
      ;;
    *)
      continue
      ;;
  esac
  msg=${msg//%/%25}
  msg=${msg//$'\r'/%0D}
  msg=${msg//$'\n'/%0A}
  printf '::%s title=sorometer::%s\n' "$level" "$msg"
done < "$log_file"
