on run {daemon_file, agent_file, user, cleanup, prefs_dir}

  -- prefs_dir: the person's settings folder as the app names it
  -- (sk.neode.NeoDesk-Desktop); root's has the same name
  set prefs_toml to quoted form of (prefs_dir & "/RustDesk.toml")
  set prefs2_toml to quoted form of (prefs_dir & "/RustDesk2.toml")
  set root_prefs_dir to quoted form of ("/var/root/Library/Preferences/" & (do shell script "basename " & quoted form of prefs_dir) & "/")

  set sh1 to "echo " & quoted form of daemon_file & " > /Library/LaunchDaemons/sk.neode.neodesk_service.plist && chown root:wheel /Library/LaunchDaemons/sk.neode.neodesk_service.plist;"

  set sh2 to "echo " & quoted form of agent_file & " > /Library/LaunchAgents/sk.neode.neodesk_server.plist && chown root:wheel /Library/LaunchAgents/sk.neode.neodesk_server.plist;"

  set sh3 to "umask 077; mkdir -p " & root_prefs_dir & " && cp -n " & prefs_toml & " " & root_prefs_dir & ";"

  set sh4 to "cp -n " & prefs2_toml & " " & root_prefs_dir & ";"

  set sh5 to "launchctl bootout system/sk.neode.neodesk_service 2>/dev/null || launchctl unload -w /Library/LaunchDaemons/sk.neode.neodesk_service.plist 2>/dev/null || true; launchctl bootstrap system /Library/LaunchDaemons/sk.neode.neodesk_service.plist 2>/dev/null || launchctl load -w /Library/LaunchDaemons/sk.neode.neodesk_service.plist;"

  -- The bundles of the app's names before the rename, removed as root
  set sh to sh1 & sh2 & sh3 & sh4 & cleanup & sh5

  do shell script sh with prompt "ND_ADMIN_PROMPT" with administrator privileges
end run
