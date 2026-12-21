# The still of the presets: one saved, the list, and one applied whose
# devices are not connected.
#
#   cd demo && ./render.sh presets

Output "/tmp/soundmeister-presets.mp4"

Set Shell bash
Set FontFamily "JetBrainsMono NF"
Set Theme "Catppuccin Mocha"
Set FontSize 15
Set Width 1240
Set Height 300
Set Padding 20
Set Framerate 24
Set TypingSpeed 60ms

Hide
Type "./stage.sh up >/dev/null 2>&1"
Enter
Sleep 9s
# `exec`, so a stage that refuses to open takes the terminal with it: without it
# the script exits, the outer shell survives, and every keystroke after this
# lands in the real home.
Type "exec ./stage.sh shell"
Enter
Sleep 1.5s
Show

Type "soundmeister preset save movies -o tv"
Enter
Sleep 1.5s
Type "soundmeister preset apply calls"
Enter
Sleep 2s
Type "soundmeister preset"
Enter
Sleep 2s
Screenshot ../readme-assets/presets.png
Sleep 500ms
