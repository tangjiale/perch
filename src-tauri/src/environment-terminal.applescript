on run argv
    if not (application id "com.apple.Terminal" is running) then return "closed"
    set reloadCommand to item 1 of argv
    try
        tell application id "com.apple.Terminal"
            if (count of windows) is 0 then return "closed"
            set targetTab to selected tab of front window
            set targetTTY to tty of targetTab
            if busy of targetTab then return "busy"
            set hasZsh to false
            repeat with procName in (processes of targetTab)
                set procText to procName as text
                if procText is in {"zsh", "-zsh", "/bin/zsh"} then
                    if hasZsh then return "unsupported"
                    set hasZsh to true
                else if procText is not in {"login", "login -fp"} then
                    return "unsupported"
                end if
            end repeat
            if not hasZsh then return "unsupported"
            if (tty of selected tab of front window) is not targetTTY or (busy of targetTab) then return "busy"
            do script reloadCommand in targetTab
        end tell
        return "sent"
    on error number errNum
        if errNum is -1743 or errNum is -1744 then return "denied"
        return "unknown"
    end try
end run
