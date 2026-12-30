#!/bin/bash
# Run the offscreen Mac acceptance scenario with a disposable profile.
set -euo pipefail
umask 077
app=${1:?Executable}
out=$(mktemp -d "${2:?Scratch directory}/shell.XXXXXXXX")
rev=${3:?Expected build}
[[ $rev =~ ^[a-f0-9]{8}$ && -x "$app" && ! -L "$app" ]]
cd "$out"
mkdir profile tmp
export HOME="$out/profile" CFFIXED_USER_HOME="$out/profile" XDG_CONFIG_HOME="$out/profile" TMPDIR="$out/tmp"
nice -n 16 "$app" --scenario shell --clip --size 1280x720 --out "$out/frames" >launch.log 2>&1 || {
    tail -16 launch.log
    exit 1
}
for proof in 'scenario shell completed cleanly' 'matched 1000 complete mountain snapshots' \
    'Saved 60 replay frames and restored the camera'; do
    grep -F "$proof" launch.log
done
grep -q "commit=$rev " frames/logbook/sessions/session-*.log
for scene in 01-title 02-parks 02-overview 05-ski 06-crash 10-replay 11-map 14-quit; do
    [[ -s "frames/$scene.png" ]]
done
movies=(frames/Firn-clip-*.mp4)
[[ ${#movies[@]} == 1 && -s ${movies[0]} ]]
ffprobe -v error -select_streams v:0 -show_entries stream=codec_name,nb_frames,avg_frame_rate \
    -of csv=p=0 "${movies[0]}" | grep -Fx 'h264,60/1,60'
ffmpeg -v error -xerror -threads 2 -i "${movies[0]}" -map 0:v -f null -
echo "Verified $rev at $out"
