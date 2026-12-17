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

```json
{
  "VIDEO_DIR": {
    "type": "string",
    "max_length": 1024,
    "default": "videos",
    "description": "Absolute directory or path relative to the executable containing MP4 files.",
    "optional": false,
    "nullable": false
  },
  "VIDEO_FPS": {
    "type": "int",
    "min": 1,
    "max": 60,
    "default": 20,
    "description": "Video playback frames per second.",
    "optional": false,
    "nullable": false
  },
  "UI_FPS": {
    "type": "int",
    "min": 1,
    "max": 30,
    "default": 5,
    "description": "Maximum menu frames per second.",
    "optional": false,
    "nullable": false
  },
  "WIDTH": {
    "type": "int",
    "min": 32,
    "max": 256,
    "default": 128,
    "description": "Frame width in pixels. Match the display.",
    "optional": false,
    "nullable": false
  },
  "HEIGHT": {
    "type": "int",
    "min": 24,
    "max": 128,
    "default": 64,
    "description": "Frame height in pixels. Match the display.",
    "optional": false,
    "nullable": false
  },
  "ITEMS_PER_PAGE": {
    "type": "int",
    "min": 1,
    "max": 12,
    "default": 4,
    "description": "Maximum menu items per page. The screen height may lower this limit.",
    "optional": false,
    "nullable": false
  },
  "SEEK_SECONDS": {
    "type": "int",
    "min": 1,
    "max": 600,
    "default": 5,
    "description": "Seconds to seek on each turn during playback.",
    "optional": false,
    "nullable": false
  }
}
```

## Input

```json
{
  "encoder_action": {
    "type": "string",
    "codec": "utf8",
    "max_bytes": 6,
    "enum": [
      "One",
      "Double",
      "Long",
      "Right",
      "Left"
    ],
    "qos": 0,
    "description": "Bare UTF-8 action from the display encoder.",
    "examples": {
      "Turn left": "Left",
      "Turn right": "Right",
      "Click": "One",
      "Double-click": "Double",
      "Hold": "Long"
    },
    "optional": false,
    "nullable": false
  },
  "update": {
    "type": "object",
    "qos": 1,
    "description": "Update the Unit program to the specified version.",
    "fields": {
      "command": {
        "type": "string",
        "max_bytes": 16,
        "enum": [
          "Update"
        ],
        "optional": false,
        "nullable": false
      },
      "pu_tag_version": {
        "type": "string",
        "max_bytes": 4096,
        "optional": false,
        "nullable": false
      },
      "asset_url": {
        "type": "string",
        "max_bytes": 2048,
        "optional": false,
        "nullable": false
      },
      "asset_name": {
        "type": "string",
        "max_bytes": 4096,
        "optional": false,
        "nullable": false
      }
    },
    "optional": false,
    "nullable": false,
    "extra": false,
    "codec": "json"
  },
  "env_update": {
    "type": "object",
    "qos": 1,
    "description": "Download and apply the current .env.",
    "fields": {
      "command": {
        "type": "string",
        "max_bytes": 16,
        "enum": [
          "EnvUpdate"
        ],
        "optional": false,
        "nullable": false
      }
    },
    "optional": false,
    "nullable": false,
    "extra": false,
    "codec": "json"
  },
  "io_topics_update": {
    "type": "object",
    "qos": 1,
    "description": "Download the current io_topics.yml and update subscriptions.",
    "fields": {
      "command": {
        "type": "string",
        "max_bytes": 16,
        "enum": [
          "IOTopicsUpdate"
        ],
        "optional": false,
        "nullable": false
      }
    },
    "optional": false,
    "nullable": false,
    "extra": false,
    "codec": "json"
  },
  "log_sync": {
    "type": "object",
    "qos": 1,
    "description": "Send stored logs through the log Output.",
    "fields": {
      "command": {
        "type": "string",
        "max_bytes": 16,
        "enum": [
          "LogSync"
        ],
        "optional": false,
        "nullable": false
      }
    },
    "optional": false,
    "nullable": false,
    "extra": false,
    "codec": "json"
  },
  "reset": {
    "type": "object",
    "qos": 1,
    "description": "Restart the device or program.",
    "fields": {
      "command": {
        "type": "string",
        "max_bytes": 16,
        "enum": [
          "Reset"
        ],
        "optional": false,
        "nullable": false
      }
    },
    "optional": false,
    "nullable": false,
    "extra": false,
    "codec": "json"
  }
}
```

## Output

```json
{
  "library_list": {
    "type": "object",
    "codec": "json",
    "qos": 0,
    "description": "Bounded list of relative MP4 paths and their readiness.",
    "fields": {
      "total": {
        "type": "int",
        "min": 0,
        "max": 4096,
        "optional": false,
        "nullable": false
      },
      "truncated": {
        "type": "bool",
        "optional": false,
        "nullable": false
      },
      "files": {
        "type": "array",
        "max_items": 128,
        "items": {
          "type": "object",
          "fields": {
            "path": {
              "type": "string",
              "max_bytes": 192,
              "optional": false,
              "nullable": false
            },
            "status": {
              "type": "string",
              "max_bytes": 7,
              "enum": [
                "Pending",
                "Ready",
                "Error"
              ],
              "optional": false,
              "nullable": false
            }
          },
          "optional": false,
          "nullable": false,
          "extra": false
        },
        "optional": false,
        "nullable": false
      }
    },
    "optional": false,
    "nullable": false,
    "extra": false,
    "routing": "broadcast"
  },
  "frame_stream": {
    "type": "bytes",
    "codec": "raw",
    "max_bytes": 4114,
    "qos": 0,
    "description": "Independent PUF2 monochrome frame for the configured display.",
    "optional": false,
    "nullable": false,
    "routing": "broadcast"
  },
  "state": {
    "type": "object",
    "description": "Report the program version and system state.",
    "fields": {
      "pu_tag_version": {
        "type": "string",
        "max_bytes": 4096,
        "optional": false,
        "nullable": false
      },
      "time": {
        "type": "object",
        "optional": true,
        "fields": {
          "uptime": {
            "type": "int",
            "min": 0,
            "unit": "ms",
            "optional": true,
            "description": "Time elapsed since the Unit client initialized.",
            "nullable": false,
            "max": 9223372036854775807
          },
          "current_datetime": {
            "type": "int",
            "min": 0,
            "unit": "ms",
            "optional": true,
            "description": "Current device time in milliseconds since the Unix epoch.",
            "nullable": false,
            "max": 9223372036854775807
          }
        },
        "nullable": false,
        "extra": false
      },
      "memory": {
        "type": "object",
        "optional": true,
        "fields": {
          "ram_free": {
            "type": "int",
            "min": 0,
            "unit": "By",
            "optional": true,
            "nullable": false,
            "max": 9223372036854775807
          },
          "ram_size": {
            "type": "int",
            "min": 0,
            "unit": "By",
            "optional": true,
            "nullable": false,
            "max": 9223372036854775807
          },
          "flash_free": {
            "type": "int",
            "min": 0,
            "unit": "By",
            "optional": true,
            "nullable": false,
            "max": 9223372036854775807
          },
          "flash_size": {
            "type": "int",
            "min": 0,
            "unit": "By",
            "optional": true,
            "nullable": false,
            "max": 9223372036854775807
          }
        },
        "nullable": false,
        "extra": false
      },
      "network": {
        "type": "object",
        "optional": true,
        "fields": {
          "ip": {
            "type": "string",
            "max_bytes": 45,
            "optional": true,
            "nullable": false
          },
          "netmask": {
            "type": "string",
            "max_bytes": 45,
            "optional": true,
            "nullable": false
          },
          "gateway": {
            "type": "string",
            "max_bytes": 45,
            "optional": true,
            "nullable": false
          }
        },
        "nullable": false,
        "extra": false
      },
      "cpu": {
        "type": "object",
        "optional": true,
        "fields": {
          "frequency": {
            "type": "int",
            "min": 0,
            "unit": "Hz",
            "optional": true,
            "nullable": false,
            "max": 9223372036854775807
          },
          "cores": {
            "type": "int",
            "min": 1,
            "optional": true,
            "description": "Number of logical CPU cores.",
            "nullable": false,
            "max": 9223372036854775807
          }
        },
        "nullable": false,
        "extra": false
      }
    },
    "optional": false,
    "nullable": false,
    "extra": false,
    "codec": "json",
    "qos": 0,
    "routing": "broadcast"
  },
  "log": {
    "type": "array",
    "description": "Send a batch of log entries.",
    "min_items": 1,
    "items": {
      "type": "object",
      "fields": {
        "level": {
          "type": "string",
          "max_bytes": 16,
          "enum": [
            "Debug",
            "Info",
            "Warning",
            "Error",
            "Critical"
          ],
          "optional": false,
          "nullable": false
        },
        "text": {
          "type": "string",
          "max_bytes": 4096,
          "optional": false,
          "nullable": false
        },
        "create_datetime": {
          "type": "string",
          "max_bytes": 64,
          "optional": true,
          "nullable": false
        }
      },
      "optional": false,
      "nullable": false,
      "extra": false
    },
    "optional": false,
    "nullable": false,
    "codec": "json",
    "qos": 0,
    "routing": "broadcast"
  }
}
```
