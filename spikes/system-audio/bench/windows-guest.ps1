# Runs in the Windows guest as the interactive test user (scheduled task), from the folder that
# holds system-audio-spike.exe and others-feed.wav. Plays the feed on the default output device
# while the spike records, then writes timing.json and analysis.json next to the WAV files.
#   windows-guest.ps1 -Seconds 600 -Out run1 [-DenyMic]
# -DenyMic turns off "Let desktop apps access your microphone" for this user during the run and
# restores it after, to see what a missing permission looks like to the app.
param([int]$Seconds = 20, [string]$Out = 'run', [switch]$DenyMic)
$ErrorActionPreference = 'Continue'
$dir = Split-Path -Parent $MyInvocation.MyCommand.Path
$exe = Join-Path $dir 'system-audio-spike.exe'
$out = Join-Path $dir $Out
New-Item -ItemType Directory -Force $out | Out-Null
$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone\NonPackaged'
if ($DenyMic) {
  New-Item -Force $key | Out-Null
  $before = (Get-ItemProperty $key -ErrorAction SilentlyContinue).Value
  Set-ItemProperty $key -Name Value -Value 'Deny'
}
& $exe devices *> (Join-Path $out 'devices.txt')
$player = New-Object Media.SoundPlayer (Join-Path $dir 'others-feed.wav')
$player.Load()
$player.Play()
& $exe record --seconds $Seconds --out $out *> (Join-Path $out 'record.log')
"record exit $LASTEXITCODE" | Add-Content (Join-Path $out 'record.log')
$player.Stop()
if ($DenyMic) {
  if ($before) { Set-ItemProperty $key -Name Value -Value $before } else { Remove-ItemProperty $key -Name Value }
}
if (Test-Path (Join-Path $out 'others.wav')) {
  & $exe analyze --dir $out *> (Join-Path $out 'analyze.log')
}
'done' | Set-Content (Join-Path $out 'DONE')
