#!/usr/bin/env bash
set -euo pipefail

if [[ $# != 1 ]]; then
    printf 'Usage: %s OUTPUT_DIR\n' "$0" >&2
    exit 2
fi

# Use an amd64 musl host, such as Alpine with build-base, linux-headers, nasm,
# meson, ninja, pkgconf, curl, tar, xz, ca-certificates, and bash installed.
output_dir=$1
jobs=${PORTABLE_BUILD_JOBS:-4}
compiler=${CC:-cc}
ffmpeg_version=9.1
dav1d_version=1.5.3
ffmpeg_archive="ffmpeg-$ffmpeg_version.tar.xz"
dav1d_archive="dav1d-$dav1d_version.tar.xz"

build_dir=$(mktemp -d)
trap 'rm -rf -- "$build_dir"' EXIT
sources="$build_dir/sources"
prefix="$build_dir/install"
mkdir -p -- "$output_dir" "$sources"

curl --fail --location --silent --show-error --retry 3 \
    "https://ffmpeg.org/releases/$ffmpeg_archive" --output "$sources/$ffmpeg_archive"
curl --fail --location --silent --show-error --retry 3 \
    "https://download.videolan.org/pub/videolan/dav1d/$dav1d_version/$dav1d_archive" \
    --output "$sources/$dav1d_archive"

cat > "$sources/SHA256SUMS" <<EOF
1a4d394ae63d190a526cd052eb4415c156b5c5e2df37efab41a7de0b8fde2433  $ffmpeg_archive
732010aa5ef461fa93355ed2c6c5fedb48ddc4b74e697eaabe8907eaeb943011  $dav1d_archive
EOF

(
    cd "$sources"
    sha256sum -c SHA256SUMS
)
tar -xJf "$sources/$ffmpeg_archive" -C "$build_dir"
tar -xJf "$sources/$dav1d_archive" -C "$build_dir"

ffmpeg_dir="$build_dir/ffmpeg-$ffmpeg_version"
dav1d_dir="$build_dir/dav1d-$dav1d_version"
dav1d_build="$build_dir/dav1d-build"
CC="$compiler" meson setup "$dav1d_build" "$dav1d_dir" \
    --prefix="$prefix" --libdir=lib --buildtype=release --default-library=static \
    --wrap-mode=nodownload -Denable_tests=false -Denable_tools=false
meson compile -C "$dav1d_build" -j "$jobs"
meson install -C "$dav1d_build" --no-rebuild

(
    cd "$ffmpeg_dir"
    PKG_CONFIG_PATH="$prefix/lib/pkgconfig" ./configure \
        --cc="$compiler" --ld="$compiler" --extra-ldflags=-static --pkg-config-flags=--static \
        --disable-autodetect --disable-everything --disable-doc --disable-debug \
        --disable-network --disable-ffplay --disable-shared --enable-static --disable-avdevice \
        --enable-protocol=file,pipe --enable-demuxer=mov --enable-muxer=rawvideo \
        --enable-libdav1d --enable-decoder=h264,hevc,mpeg4,vp9,vp8,mjpeg,mpeg2video,libdav1d \
        --enable-encoder=rawvideo --enable-parser=h264,hevc,mpeg4video,vp9,vp8,mjpeg,mpegvideo,av1 \
        --enable-filter=fps,scale,format
    make -j "$jobs" ffmpeg ffprobe
)

for tool in ffmpeg ffprobe; do
    binary="$ffmpeg_dir/$tool"
    headers=$(LC_ALL=C readelf -hlWd "$binary")
    if ! grep -q 'Machine:.*Advanced Micro Devices X86-64' <<< "$headers" \
        || grep -Eq '[[:space:]]INTERP[[:space:]]|\(NEEDED\)' <<< "$headers"; then
        printf '%s must be a statically linked amd64 executable\n' "$tool" >&2
        exit 1
    fi
done

create_tar() {
    local directory=$1
    shift
    tar --format=ustar --mtime=@0 --owner=0 --group=0 -C "$directory" -cf - "$@"
}

create_tar "$ffmpeg_dir" ffmpeg ffprobe | xz -6 -T1 -c > "$build_dir/media.tar.xz"
install -m 644 /etc/ssl/certs/ca-certificates.crt "$build_dir/ca-certificates.crt"

install -m 644 "$ffmpeg_dir/COPYING.LGPLv2.1" "$sources/ffmpeg-COPYING.LGPLv2.1"
install -m 644 "$ffmpeg_dir/LICENSE.md" "$sources/ffmpeg-LICENSE.md"
install -m 644 "$dav1d_dir/COPYING" "$sources/dav1d-COPYING"
install -m 755 "$0" "$sources/build-portable-media.sh"
create_tar "$sources" "$ffmpeg_archive" "$dav1d_archive" SHA256SUMS \
    ffmpeg-COPYING.LGPLv2.1 ffmpeg-LICENSE.md dav1d-COPYING build-portable-media.sh \
    > "$build_dir/mp4-streaming-media-sources.tar"

mv -- "$build_dir/media.tar.xz" "$build_dir/ca-certificates.crt" \
    "$build_dir/mp4-streaming-media-sources.tar" "$output_dir/"
