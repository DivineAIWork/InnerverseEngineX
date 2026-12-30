# The video file

`enginex render video.json -o video.mp4` processes a file like this into a video. All paths start from the folder of the file and stay inside it.

| Field | What it is |
|---|---|
| `width`, `height` | the size in pixels, both even numbers |
| `fps` | pictures per second, 30 when it is not there |
| `crf` | the quality: 18 when it is not there, a lower number is better and larger |
| `preset` | how hard x264 works, `medium` when it is not there |
| `api` | the name of the object on the pages, `enginex` when it is not there |
| `scenes` | a list of `{ "page": "one.html", "seconds": 3 }` |
| `sound` | see below; a video without it is silent |
| `cover` | a JPEG or PNG that file managers show for the video |

A page may load other files with relative links, just as it does when you open it in a browser through a local web server. A page can also load things from the internet.

## Sound

WAV, MP3 and OGG files can be used. Times and lengths are in seconds, and volumes go from 0 to 1.

```json
{
  "loudness": -14,
  "voices": [
    { "url": "media/hello.wav", "at": 0.5, "loudness": -16 }
  ],
  "music": { "url": "media/music.mp3", "volume": 0.8, "duckDb": 6, "fadeIn": 1, "fadeOut": 2 },
  "effects": [
    { "url": "media/click.wav", "at": 3, "volume": 0.5 }
  ]
}
```

| Field | What it is |
|---|---|
| `seconds` | how long the sound is, the length of the video when it is not there |
| `lead` | silence before everything else |
| `loudness` | the loudness of the whole in LUFS, -14 when it is not there |
| `peak` | the highest peak, 0.85 when it is not there |

**`voices`**: `url`, `at`, and when they are wanted `loudness` (brings the voice to this loudness first), `from` and `to` (the part of the file that plays), `speed` (the pitch stays), `volume`, `softStart` and `softEnd` (soften a cut, so that it does not click).

**`music`**: `url`, `volume`, `loudness` (what volume 1 means, -20 when it is not there), `duckDb` (how much quieter it is while somebody speaks, 6 when it is not there, 0 for not at all), `fadeIn`, `fadeOut`, `offset` (where in the file it starts) and `lifts` (parts that are louder, such as `{ "from": 10, "to": 14, "db": 2 }`). Music that is too short is repeated.

**`effects`**: `url`, `at` and `volume`.
