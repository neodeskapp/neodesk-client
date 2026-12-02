set sh1 to "launchctl unload -w /Library/LaunchDaemons/sk.neode.neodesk_service.plist;"
set sh2 to "/bin/rm /Library/LaunchDaemons/sk.neode.neodesk_service.plist;"
set sh3 to "/bin/rm /Library/LaunchAgents/sk.neode.neodesk_server.plist;"

set lift to quoted form of "/Applications/RustDesk.app/Contents/MacOS/RustDesk"
set sh to sh1 & sh2 & sh3 & lift & " --lift-resource-rules;"
do shell script sh with prompt "ND_ADMIN_PROMPT" with administrator privileges