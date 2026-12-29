-- 把 Drifting 窗口里读屏看得到的东西列出来，找不到按钮时看
on run
	set out to ""
	tell application "System Events" to tell (first process whose bundle identifier is "cc.drifting.client")
		set out to out & "windows " & (count of windows) & linefeed
		repeat with e in (entire contents of front window)
			set line_ to ""
			try
				set line_ to line_ & (role of e as text)
			end try
			try
				set line_ to line_ & " n=" & (name of e as text)
			end try
			try
				set line_ to line_ & " d=" & (description of e as text)
			end try
			try
				set line_ to line_ & " v=" & (value of e as text)
			end try
			try
				set line_ to line_ & " @" & (item 1 of (position of e as list) as text) & "," & (item 2 of (position of e as list) as text)
			end try
			set out to out & line_ & linefeed
		end repeat
	end tell
	return out
end run
