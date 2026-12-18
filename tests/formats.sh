#!/bin/sh
set -eu
dir=$(mktemp -d)
trap 'rm -f "$dir"/tone.wav "$dir"/tone.mp3 "$dir"/tone.flac; rmdir "$dir"' EXIT
for ext in wav mp3 flac; do
  ffmpeg -loglevel error -f lavfi -i sine=frequency=440:duration=1 "$dir/tone.$ext"
done
SEDIT_FIXTURES="$dir/tone.wav,$dir/tone.mp3,$dir/tone.flac" cargo test --release file_check
