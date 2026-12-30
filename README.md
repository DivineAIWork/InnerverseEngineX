# EngineX

EngineX turns web pages into videos on your own computer.

A scene is an ordinary HTML page, so anything a browser can draw can become a video: CSS, SVG, canvas, WebGL, charts, maths or your favourite animation library. EngineX opens the page in a browser without a window, moves it from one picture to the next, encodes the pictures with ffmpeg, puts the scenes together and mixes the voices, the music and the effects. The result is an MP4 that plays everywhere.

- **Every picture is exact.** EngineX tells the page the time of each picture, so a slow computer makes the same video as a fast one.
- **It uses the whole computer, politely.** Scenes are drawn side by side, and your own programs go first.
- **The sound is finished too.** Music becomes quieter while somebody speaks, and the whole video gets one even loudness.
- **It works alone or for a server.** Use it from the command line, or connect it to any server that speaks its [open protocol](docs/SERVER.md), and that server's videos are made on your computer.

## Install it

Download the file for your computer from the releases page of this project and open it. ffmpeg comes with it.

| Computer | File |
|---|---|
| Windows 10 and 11 | `EngineX-<version>-windows.exe` |
| Mac, from macOS 11 | `EngineX-<version>-macos.pkg` |
| Ubuntu, Debian and Mint | `EngineX-<version>-linux-x64.deb` or `-arm64.deb` |
| Fedora and openSUSE | `EngineX-<version>-linux-x64.rpm` or `-arm64.rpm` |
| Other Linux systems | `EngineX-<version>-linux-x64.tar.gz` or `-arm64.tar.gz` |

EngineX draws with Microsoft Edge or Google Chrome. On a computer that has neither, it gets a small browser from Google the first time, which is a download of about 100 MB.

## Make a video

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

## Work for a server

```
enginex connect https://video.example
```

EngineX shows a code. You give the same code on the website of the server while you are signed in there, and from then on the server's videos are made on your computer. EngineX always calls the server and never the other way round, so nothing on your computer has to be opened to the internet. The key it receives can only fetch work.

[docs/SERVER.md](docs/SERVER.md) is for people who want their own server to work with EngineX, and [docs/JOBS.md](docs/JOBS.md) describes the work itself.

A server runs its pages in the browser on your computer, just as a website does. Connect only to a server that you trust.

## Build it

You need [Rust](https://rustup.rs) 1.90 or newer, and ffmpeg with x264 on your computer.

```
cargo test
cargo run --release -- render example/video.json
```

`packaging/windows.sh`, `packaging/macos.sh` and `packaging/linux.sh` make the installers on their own systems. With `SERVER=https://video.example` in front, the installed EngineX connects to that server when it is opened.

| Setting | What it is |
|---|---|
| `ENGINEX_DIR` | where the connection and the finished scenes are kept |
| `ENGINEX_BROWSER` | the path of the browser, or `download` for the small one from Google |
| `ENGINEX_FFMPEG` | the path of ffmpeg |

## Licence

EngineX is free software under the [Apache License 2.0](LICENSE). The installers also have a copy of ffmpeg, which is a separate program under the GNU General Public License, version 3 or later. It is not in this repository. The `licences` folder of every installation has the words of all licences and says where the sources are.
