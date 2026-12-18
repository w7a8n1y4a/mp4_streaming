# mp4-streaming

Browses a local MP4 library and streams monochrome frames to a Pepeunit display.

Parameter | Implementation
-- | --
Type | controller
Platforms | linux-amd64
Contract version | v1

## Work algorithm

The Unit indexes MP4 files and folders periodically. When you select a video, FFmpeg decodes, scales, and converts it to grayscale. The Unit enhances contrast and edges, then applies Floyd–Steinberg dithering. It keeps a small buffer of decoded frames in memory.

In menus, turn the encoder to move, click to select, and hold to go back. In the library, double-click a file for details or a directory to play its videos. Random playback shuffles the library. The Actions menu can rescan files and show Unit information.

During playback, click to pause or resume, turn to seek, and hold to return. The Unit loops the selected video or playlist.

`frame_stream` sends each changed image as an independent PUF2 binary frame with vertically packed pixels and nominal frame rate. Each frame uses run-length encoding when smaller than the raw pixel data. `library_list` publishes a bounded catalog snapshot on changes and reconnection.

## Installation

1. Use Linux amd64. The release executable includes FFmpeg, ffprobe, and fallback TLS CA certificates. It supports MP4 video with H.264, HEVC, MPEG-4 Part 2, AV1, VP8, VP9, MJPEG, and MPEG-2.
2. Create a Unit in Pepeunit, select the release tag and `mp4-streaming-linux-amd64.bin`, then save the environment. Match `WIDTH` and `HEIGHT` to the display.
3. Download the executable and `.env` from Pepeunit into the same directory. Put MP4 files in `videos/` there or set `VIDEO_DIR` to a different directory.
4. Link the display's `encoder_action` output to this Unit's `encoder_action` input. Link this Unit's `frame_stream` output to the display's `frame_stream` input.
5. Run `chmod +x mp4-streaming-linux-amd64.bin` and `./mp4-streaming-linux-amd64.bin`. Check that the Unit comes online and the display shows the menu.

If a video shows an error, check the process's standard error for details from `ffprobe` or `ffmpeg`.
On systems that disallow executable memory files, the Unit extracts the tools to a temporary directory. Set `TMPDIR` to a writable directory that allows executable files if the system default prevents execution.

The release bundles FFmpeg and dav1d. Their source archives include the licenses, and the build script specifies the exact configuration. [FFmpeg 9.1 source](https://ffmpeg.org/releases/ffmpeg-9.1.tar.xz) · [dav1d 1.5.3 source](https://download.videolan.org/pub/videolan/dav1d/1.5.3/dav1d-1.5.3.tar.xz) · [Build script](ci/build-portable-media.sh)

## Environment

| Name | Type | Default | Description |
| --- | --- | --- | --- |
| `VIDEO_DIR` | `string` | `"videos"` | Absolute directory or path relative to the executable containing MP4 files. |
| `VIDEO_FPS` | `int` | `20` | Video playback frames per second. |
| `UI_FPS` | `int` | `5` | Maximum menu frames per second. |
| `WIDTH` | `int` | `128` | Frame width in pixels. Match the display. |
| `HEIGHT` | `int` | `64` | Frame height in pixels. Match the display. |
| `ITEMS_PER_PAGE` | `int` | `4` | Maximum menu items per page. The screen height may lower this limit. |
| `SEEK_SECONDS` | `int` | `5` | Seconds to seek on each turn during playback. |

## Input

| Topic | Type | QoS | Description |
| --- | --- | --- | --- |
| `encoder_action` | `string` | `0` | Bare UTF-8 action from the display encoder. |
| `update` | `object` | `1` | Update the Unit program to the specified version. |
| `env_update` | `object` | `1` | Download and apply the current .env. |
| `io_topics_update` | `object` | `1` | Download the current io_topics.yml and update subscriptions. |
| `log_sync` | `object` | `1` | Send stored logs through the log Output. |
| `reset` | `object` | `1` | Restart the device or program. |

### Commands

- `encoder_action` · `Turn left`, `Turn right`, `Click`, `Double-click`, `Hold`

## Output

| Topic | Type | QoS | Description |
| --- | --- | --- | --- |
| `library_list` | `object` | `0` | Bounded list of relative MP4 paths and their readiness. |
| `frame_stream` | `bytes` | `0` | Independent PUF2 monochrome frame for the configured display. |
| `state` | `object` | `0` | Report the program version and system state. |
| `log` | `array` | `0` | Send a batch of log entries. |
