#!/usr/bin/env bash
# 崩溃上报（REL-030）：正式身份、hardened runtime 的包故意崩一次。报告发到只给演练用的 Sentry 项目，
# 发没发到由负责人在那边看。先正常退出一次，确认旁路进程不会让系统报「意外退出」。
source "$RUNNER_TEMP/h.sh"
reports() { find "$HOME/Library/Logs/DiagnosticReports" -iname '*drifting*' 2>/dev/null | wc -l | tr -d ' '; }
start_new probe-crash; sleep 25
ps -axo pid,ppid,command | grep '[D]rifting.app' | sed 's/ --.*//' > "$EV/crash-processes.txt"
quit; sleep 5
[ "$(reports)" = 0 ] || die '正常退出被系统记成了崩溃'
ok '崩溃上报开着时正常退出，系统没有记崩溃'
start_new probe-crash-2; sleep 25
MAIN=$(pgrep -P 1 -f '/Applications/Drifting.app/Contents/MacOS/' | head -n 1)
kill -ABRT "$MAIN"; sleep 20
find "$OWN/crashes" -type f 2>/dev/null | sed "s|$HOME|~|" > "$EV/crash-files.txt" || true
start_new probe-crash-3; sleep 30; shot 08-after-crash
grep -q window_opened "$EV/probe-crash-3.jsonl" || die '崩过以后打不开了'
ok '故意崩了一次，再打开正常'
quit
rm -rf "$HOME"/Library/Logs/DiagnosticReports/*rifting*
