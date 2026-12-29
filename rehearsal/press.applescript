-- 用法：osascript press.applescript <名字里含的字> [最多等几秒]。按名字点 Drifting 窗口里的一个控件。
on run argv
	set wanted to item 1 of argv
	set limit to 10
	if (count of argv) > 1 then set limit to (item 2 of argv) as integer
	repeat limit times
		tell application "System Events" to tell (first process whose bundle identifier is "cc.drifting.client")
			set frontmost to true
			repeat with e in (entire contents of front window)
				try
					set said to (name of e as text) & " " & (description of e as text)
					if said contains wanted then
						perform action "AXPress" of e
						return "pressed: " & said
					end if
				end try
			end repeat
		end tell
		delay 1
	end repeat
	error "not found: " & wanted
end run
