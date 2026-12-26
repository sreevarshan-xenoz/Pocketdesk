#!/bin/sh
# The FFmpeg libraries the Windows server has inside it (core's
# `inproc-windows`: NVENC with no ffmpeg.exe in between), as static libraries.
#
#   sh packaging/windows/build-ffmpeg.sh <folder>
#
# then build with FFMPEG_DIR=<folder> (docs/development-setup.md section 4a).
# Run it in an MSYS2 UCRT64 or MinGW-w64 shell with gcc, make, nasm and
# pkgconf, or on Linux with the x86_64-w64-mingw32 cross compiler. It takes a
# few minutes once; nothing is built again while <folder> holds this version.
#
# Only NVIDIA's two encoders and the colour conversion are in it, a few
# megabytes in the program (libavformat is there, with no format in it, since
# ffmpeg-next does not build without it). No GPL or non-free part is on: FFmpeg stays under
# the LGPL 2.1 or later (NOTICE names it).
set -eu

FFMPEG=8.0.1
FFMPEG_SHA256=05ee0b03119b45c0bdb4df654b96802e909e0a752f72e4fe3794f487229e5a41
NV=12.1.14.0
NV_SHA256=62b30ab37e4e9be0d0c5b37b8fee4b094e38e570984d56e1135a6b6c2c164c9f

[ $# -eq 1 ] || { echo "usage: $0 <folder>" >&2; exit 2; }
mkdir -p "$1"
out=$(cd "$1" && pwd)
stamp="$FFMPEG $NV $(cksum <"$0")"
if [ "$(cat "$out/built" 2>/dev/null || true)" = "$stamp" ]; then
    echo "FFmpeg $FFMPEG is already in $out"
    exit 0
fi

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
fetch() { # <url> <sha256> <name>
    curl -fsSL --retry 3 -o "$work/$3" "$1"
    echo "$2  $work/$3" | sha256sum -c - >/dev/null || { echo "$3 is not the file expected" >&2; exit 1; }
    tar -xf "$work/$3" -C "$work"
}
fetch "https://ffmpeg.org/releases/ffmpeg-$FFMPEG.tar.xz" "$FFMPEG_SHA256" ffmpeg.tar.xz
fetch "https://github.com/FFmpeg/nv-codec-headers/releases/download/n$NV/nv-codec-headers-$NV.tar.gz" "$NV_SHA256" nv.tar.gz

make -s -C "$work/nv-codec-headers-$NV" PREFIX="$out" install >/dev/null
export PKG_CONFIG_PATH="$out/lib/pkgconfig"

cross=
case $(uname -s) in Linux) cross="--cross-prefix=x86_64-w64-mingw32- --pkg-config=pkg-config" ;; esac
mkdir "$work/build"
cd "$work/build"
# shellcheck disable=SC2086 # $cross is two options or none
"../ffmpeg-$FFMPEG/configure" --prefix="$out" --target-os=mingw32 --arch=x86_64 $cross \
    --enable-static --disable-shared --disable-programs --disable-doc \
    --disable-everything --disable-autodetect --disable-network \
    --disable-avdevice --disable-avfilter --disable-swresample \
    --enable-w32threads --enable-ffnvcodec --enable-nvenc --enable-d3d11va \
    --enable-encoder=h264_nvenc,hevc_nvenc >configure.log || { tail -n 30 configure.log ffbuild/config.log >&2; exit 1; }
grep -q '^License: LGPL version 2.1 or later' configure.log || { echo "FFmpeg is not under the LGPL here" >&2; exit 1; }
make -s -j"$(nproc)" >make.log 2>&1 || { tail -n 30 make.log >&2; exit 1; }
make -s install >/dev/null
# D3D12 is not in it, and its header would ask the bindings for one that older
# MinGW headers (Ubuntu 24.04's) do not have.
rm -f "$out/include/libavutil/hwcontext_d3d12va.h"
cp "../ffmpeg-$FFMPEG/COPYING.LGPLv2.1" "$out/"
echo "$stamp" >"$out/built"
echo "FFmpeg $FFMPEG is in $out"
