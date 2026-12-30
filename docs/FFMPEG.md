# About ffmpeg

EngineX makes its video files with [ffmpeg](https://ffmpeg.org). This software uses a separate program from the FFmpeg project, and EngineX is not made by that project or connected with it. FFmpeg is a trademark of Fabrice Bellard.

## EngineX does not hand out ffmpeg

No copy of ffmpeg is in this repository or in the installers. EngineX looks for one on the computer first. When there is no suitable one, it gets a copy straight from a publisher of ffmpeg the first time it is opened, and says so in its window.

There is a reason for this. EngineX needs an ffmpeg with x264, and such an ffmpeg is under the GNU General Public License (GPL). Whoever hands out a copy also has to offer the exact source of ffmpeg and of every library that is built into it, which can be more than thirty. The publishers know what they put into their copies. We do not, so we do not hand them out. Some copies on the internet were even built with parts that nobody may pass on, and EngineX never gets one of those.

EngineX itself is under the Apache License 2.0. It starts ffmpeg as a program of its own, gives it pictures and sound, and reads the finished file. None of ffmpeg's code is in EngineX.

## Which ffmpeg EngineX uses

The first one of these that is there and can use x264:

1. one that lies beside the EngineX program,
2. the one that is installed on the computer,
3. the one that EngineX got before,
4. a new download from the table below.

With `ENGINEX_FFMPEG` you choose one yourself, and EngineX then takes no other. `ENGINEX_FFMPEG=download` leaves out the one on the computer.

Every download has a fixed address and a fixed SHA-256 sum in the source of EngineX. A file with another sum is thrown away and never started.

| Computer | Version | Built by | Source |
|---|---|---|---|
| Windows | 6.1.1 | [gyan.dev](https://www.gyan.dev/ffmpeg/builds/) | [ffmpeg at the commit of this build](https://github.com/FFmpeg/FFmpeg/commit/e38092ef93) |
| Linux, x64 and arm64 | 7.0.2 | [johnvansickle.com](https://johnvansickle.com/ffmpeg/) | [ffmpeg 7.0.2](https://ffmpeg.org/releases/ffmpeg-7.0.2.tar.xz) |
| Mac with an Intel chip | 8.0 | [evermeet.cx](https://evermeet.cx/ffmpeg/) | [ffmpeg 8.0](https://ffmpeg.org/releases/ffmpeg-8.0.tar.xz) |
| Mac with an Apple chip | 9.1 | [martin-riedl.de](https://ffmpeg.martin-riedl.de) | [ffmpeg 9.1](https://ffmpeg.org/releases/ffmpeg-9.1.tar.xz) and [how it was built](https://git.martin-riedl.de/ffmpeg/build-script) |

All of them are under the [GPL version 3](https://www.gnu.org/licenses/gpl-3.0.html). The first four files come from the [ffmpeg-static](https://github.com/eugeneware/ffmpeg-static/releases/tag/b6.1.1) project, which keeps these builds at addresses that do not change. The one for Apple chips comes from its builder. The builders name the other libraries in their copies on their own pages.

The copy is kept in the `ffmpeg` folder of EngineX, with a note that says where it came from. You can delete it, or put another ffmpeg with x264 in its place, at any time.

## If you pass EngineX on

You may share EngineX and its installers under the Apache License. If you add ffmpeg to your own package, you hand it out yourself, and then the duties of its licence are yours. The FFmpeg project has a [page about this](https://ffmpeg.org/legal.html). The build stops when it finds an ffmpeg in a package, so that this does not happen by mistake.

H.264 and AAC may be covered by patents in some countries. If you make videos for a business, please find out what applies where you are.
