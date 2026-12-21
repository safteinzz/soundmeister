# The still of `soundmeister list`, and of a volume set on an app that is
# silent. A still: a listing is read, not watched.
#
#   cd demo && ./render.sh list

Output "/tmp/soundmeister-list.mp4"

Set Shell bash
Set FontFamily "JetBrainsMono NF"
Set Theme "Catppuccin Mocha"
Set FontSize 15
Set Width 1240
Set Height 440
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

Type "soundmeister set call 30"
Enter
Sleep 4s
Type "soundmeister list"
Enter
Sleep 2s
Screenshot ../readme-assets/list.png
Sleep 500ms
