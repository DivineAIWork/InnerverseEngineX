# EngineX

EngineX processes videos on your own computer. It turns web pages into the finished video file.

A scene is an ordinary HTML page, so anything a browser can draw can become a video: CSS, SVG, canvas, WebGL, charts, maths or your favourite animation library. EngineX opens the page in a browser without a window, moves it from one picture to the next, encodes the pictures with ffmpeg, puts the scenes together and mixes the voices, the music and the effects. The result is an MP4 that plays everywhere.

- **Every picture is exact.** EngineX tells the page the time of each picture, so a slow computer makes the same video as a fast one.
- **It uses the whole computer, politely.** Scenes of one or several videos are drawn side by side, as many as the processor, the memory and the graphics card have room for at that moment, and your own programs go first.
- **It keeps going.** EngineX draws with your strongest graphics card. When that one has a problem it uses the other one, and a computer without a graphics card draws everything with its processor.
- **The sound is finished too.** Music becomes quieter while somebody speaks, and the whole video gets one even loudness.
- **It works alone or for an app.** Use it from the command line, or connect it to any app that speaks its [open protocol](docs/SERVER.md), and that app's videos are processed on your computer.

## Install it

Download the file for your computer from the releases page of this project and open it.

| Computer | File |
|---|---|
| Windows 10 and 11 | `EngineX-<version>-windows.exe` |
| Mac, from macOS 12 | `EngineX-<version>-macos.pkg` |
| Ubuntu, Debian and Mint | `EngineX-<version>-linux-x64.deb` or `-arm64.deb` |
| Fedora and openSUSE | `EngineX-<version>-linux-x64.rpm` or `-arm64.rpm` |
| Other Linux systems | `EngineX-<version>-linux-x64.tar.gz` or `-arm64.tar.gz` |

EngineX draws with Microsoft Edge or Google Chrome. On a computer that has neither, it gets a small browser from Google the first time, which is a download of about 100 MB.

It makes the video files with [ffmpeg](https://ffmpeg.org). When your computer has no suitable ffmpeg, EngineX gets one from a publisher of ffmpeg the first time, and keeps it. [About ffmpeg](docs/FFMPEG.md) says from whom and under which licence.

## Process a video

This repository has an [example](example):

```
enginex render example/video.json -o video.mp4
```

`enginex scan` shows what your computer has and how fast it draws.

`video.json` names the scenes and the sound:

```json
{
  "width": 1280,
  "height": 720,
  "fps": 30,
  "scenes": [
    { "page": "one.html", "seconds": 3 },
    { "page": "two.html", "seconds": 3 }
  ],
  "sound": { "music": { "url": "media/music.wav", "volume": 0.8 } }
}
```

[docs/VIDEO-FILE.md](docs/VIDEO-FILE.md) explains everything that can be in it.

## Write a page

A page needs one object with two things in it:

```html
<script>
  window.enginex = {
    ready: document.fonts.ready,          // settles when the page can be drawn
    seek(t) {                             // draws the moment t, in seconds
      ball.style.left = 100 * t + 'px';
    },
  };
</script>
```

The same `t` must always give the same picture, so a page does not use the clock or `Math.random()`. Animation libraries fit in easily: make the animation paused, and let `seek` move it, for example with `timeline.seek(t)` in GSAP. When `seek` returns a promise, EngineX waits for it before it takes the picture. A page can also set `error` on the object to stop the video with a reason.

## Connect it to an app

Open EngineX. Press Connect in the app that should use your computer, and choose Allow in the window of EngineX. You can also type the six numbers from that window in the app. From then on the app's videos are processed there. EngineX remembers the app, so you do this once. `enginex disconnect` forgets it.

The window also shows the scenes that are being processed, and closing it ends EngineX. On a computer without a screen, run `enginex` in a terminal, and it says the same in words.

An app on another computer cannot see this window's numbers. When you know the address of its website, `enginex connect https://video.example` shows a longer code that works there from anywhere.

EngineX always calls the server of the app and never the other way round, so nothing on your computer has to be opened to the internet. The key it receives can only fetch work.

[docs/SERVER.md](docs/SERVER.md) is for people who want their own server to work with EngineX, and [docs/JOBS.md](docs/JOBS.md) describes the work itself.

An app runs its pages in the browser on your computer, just as a website does. Type the numbers only in an app that you trust.

## Build it

You need [Rust](https://rustup.rs) 1.90 or newer, and Python 3 for the installers.

```
cargo test
cargo run --release -- render example/video.json
```

### Make the installers

Each installer is made on its own kind of computer, with one command. The finished files are put into `dist/`, and nothing is uploaded.

| On | Run | You get |
|---|---|---|
| Windows | `build.cmd` | one `.exe` |
| Mac | `./build.sh` | one `.pkg` for Apple and Intel chips |
| Linux | `./build.sh` | `.deb`, `.rpm` and `.tar.gz` for the chip of that computer |

The command first says what is missing on the computer. It then runs the tests, makes the installer, and makes the example video with the packed program.

| Setting | What it is |
|---|---|
| `ENGINEX_DIR` | where the connection and the finished scenes are kept |
| `ENGINEX_BROWSER` | the path of the browser, or `download` for the small one from Google |
| `ENGINEX_FFMPEG` | the path of ffmpeg, or `download` for the one that EngineX gets by itself |

## Licence

EngineX is free software under the [Apache License 2.0](LICENSE). The `licences` folder of every installation has the licences of all libraries in it, and says where their sources are.

EngineX uses ffmpeg, which is a separate program under the GNU General Public License. No copy of it is in this repository or in the installers, and [About ffmpeg](docs/FFMPEG.md) explains why. EngineX is not connected with the FFmpeg project, and FFmpeg is a trademark of Fabrice Bellard.
