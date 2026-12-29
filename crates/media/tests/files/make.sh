#!/bin/sh
# Makes the small films and sounds that the tests play: one second each of red, green and blue, with a
# note of 440, 880 and 1320 Hz. Needs ffmpeg.
set -e
cd "$(dirname "$0")"
colour() { echo "color=$1:s=160x120:r=25:d=1,format=yuv420p"; }
note() { echo "sine=f=$1:r=$2:d=1"; }
film() {
    rate=$1; out=$2; shift 2
    ffmpeg -v error -y -f lavfi -i "$(colour red)" -f lavfi -i "$(colour lime)" -f lavfi -i "$(colour blue)" \
        -f lavfi -i "$(note 440 "$rate")" -f lavfi -i "$(note 880 "$rate")" -f lavfi -i "$(note 1320 "$rate")" \
        -filter_complex "[0][1][2]concat=n=3,noise=alls=6:allf=t,scale=out_color_matrix=bt709:out_range=tv,setparams=colorspace=bt709:range=tv[v];[3][4][5]concat=n=3:v=0:a=1,volume=4,aformat=channel_layouts=stereo[a]" \
        -map_metadata -1 -fflags +bitexact "$@" "$out"
}
sound() {
    rate=$1; out=$2; shift 2
    ffmpeg -v error -y -f lavfi -i "$(note 440 "$rate")" -f lavfi -i "$(note 880 "$rate")" -f lavfi -i "$(note 1320 "$rate")" \
        -filter_complex "[0][1][2]concat=n=3:v=0:a=1,volume=4,aformat=channel_layouts=stereo[a]" \
        -map "[a]" -map_metadata -1 -fflags +bitexact "$@" "$out"
}
H264="-map [v] -c:v libx264 -preset veryslow -bf 3 -g 40 -crf 40"
AAC="-map [a] -c:a aac -b:a 48k"
OPUS="-map [a] -c:a libopus -b:a 32k"
film 44100 end.mp4 $H264 $AAC
film 44100 start.mp4 $H264 $AAC -movflags +faststart
film 44100 pieces.mp4 $H264 $AAC -movflags +frag_keyframe+delay_moov+default_base_moof
film 44100 pieces-with-list.mp4 $H264 $AAC -movflags +frag_keyframe+delay_moov+default_base_moof+dash+global_sidx
film 48000 vp9.webm -map "[v]" -c:v libvpx-vp9 -crf 50 -b:v 0 -g 40 $OPUS
film 48000 vp8.webm -map "[v]" -c:v libvpx -b:v 40k -g 40 -auto-alt-ref 1 -map "[a]" -c:a libvorbis -q:a 0
film 48000 live.webm -map "[v]" -c:v libvpx -b:v 40k -g 40 $OPUS -live 1
film 48000 av1.webm -map "[v]" -c:v libaom-av1 -crf 55 -cpu-used 6 -g 40 $OPUS
film 48000 av1.mp4 -map "[v]" -c:v libaom-av1 -crf 55 -cpu-used 6 -g 40 $OPUS
sound 44100 sound.mp3 -c:a libmp3lame -b:a 48k
sound 44100 sound.flac -ac 1 -c:a flac
sound 44100 sound.ogg -c:a libvorbis -q:a 0
sound 48000 sound.opus -c:a libopus -b:a 32k
sound 16000 sound.wav -ac 1 -c:a pcm_s16le
sound 44100 sound.aac -c:a aac -b:a 48k -f adts
ffmpeg -v error -y -display_rotation 90 -i start.mp4 -c copy -map 0:v -fflags +bitexact turned.mp4
# Pictures and sound apart from each other, as large video websites send them.
ffmpeg -v error -y -i start.mp4 -c copy -map 0:v -fflags +bitexact -movflags +frag_keyframe+delay_moov+default_base_moof only-pictures.mp4
ffmpeg -v error -y -i vp9.webm -c copy -map 0:a -fflags +bitexact only-sound.webm
