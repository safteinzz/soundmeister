# The still of the balance: a volume for each channel, both moved together,
# then another program putting them at one level and `rebalance` undoing that.
#
#   cd demo && ./render.sh balance

Output "/tmp/soundmeister-balance.mp4"

Set Shell bash
Set FontFamily "JetBrainsMono NF"
Set Theme "Catppuccin Mocha"
Set FontSize 15
Set Width 1240
Set Height 220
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

Type "soundmeister set out 54,60"
Enter
Sleep 1.5s
Type "soundmeister set out 70"
Enter
Sleep 1.5s
Type "pactl set-sink-volume desk-speakers 50%"
Enter
Sleep 1.5s
Type "soundmeister rebalance"
Enter
Sleep 2s
Screenshot ../readme-assets/balance.png
Sleep 500ms
