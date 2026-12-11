#!/usr/bin/env bash
set -euo pipefail

if [[ $# -ne 1 ]]; then
  echo "Usage: $0 /path/to/installed/CareerAssist.app" >&2
  exit 2
fi
if [[ ${RUNNER_ENVIRONMENT:-} != github-hosted || ${RUNNER_OS:-} != macOS ]]; then
  echo "Run the first-launch check on a disposable GitHub-hosted macOS runner." >&2
  exit 1
fi

contents="$1/Contents"
plist="$contents/Info.plist"
identifier=$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$plist")
[[ $identifier == app.careerassist.desktop ]]
profile="$HOME/Library/Application Support/$identifier"
if [[ -e "$profile" || -L "$profile" ]]; then
  echo "First launch requires an unused profile: $profile" >&2
  exit 1
fi
database="$profile/careerassist.sqlite3"
executable=$(/usr/libexec/PlistBuddy -c 'Print :CFBundleExecutable' "$plist")
"$contents/MacOS/$executable" &
app_pid=$!
stop_app() {
  if kill "$app_pid" 2>/dev/null; then
    for _ in 1 2 3 4 5; do
      kill -0 "$app_pid" 2>/dev/null || break
      sleep 1
    done
    kill -KILL "$app_pid" 2>/dev/null || true
  fi
  wait "$app_pid" 2>/dev/null || true
}
trap stop_app EXIT

# Window titles and screenshots need extra macOS permissions. Owner PID and
# layer identify a normal window in the runner's current GUI session.
xcrun swift - "$app_pid" "$database" <<'SWIFT'
import CoreGraphics
import Foundation

let pid = Int32(CommandLine.arguments[1])!
let database = CommandLine.arguments[2]
for _ in 0..<60 {
    guard kill(pid, 0) == 0 else {
        fputs("CareerAssist exited during startup.\n", stderr)
        exit(1)
    }
    guard let windows = CGWindowListCopyWindowInfo(.optionOnScreenOnly, kCGNullWindowID)
            as? [[String: Any]] else {
        fputs("Cannot read windows in the runner's GUI session.\n", stderr)
        exit(1)
    }
    let visible = windows.contains { window in
        window[kCGWindowOwnerPID as String] as? Int == Int(pid)
            && window[kCGWindowLayer as String] as? Int == 0
    }
    if visible && FileManager.default.fileExists(atPath: database) {
        exit(0)
    }
    Thread.sleep(forTimeInterval: 1)
}
fputs("Timed out waiting for the CareerAssist window and database.\n", stderr)
exit(1)
SWIFT

tables=$(/usr/bin/sqlite3 -readonly "$database" "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name IN ('vacancy','story');")
[[ $tables == 2 ]]
echo "CareerAssist opened a window (PID $app_pid) and initialized its SQLite database."
