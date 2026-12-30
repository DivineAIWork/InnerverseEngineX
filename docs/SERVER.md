# Servers

Any server can give work to EngineX. EngineX always calls the server. Everything is JSON over `https`, and a problem is answered with a fitting status and `{ "error": "A sentence for the person." }`.

## Where the server is

`GET https://<website>/enginex.json` says where to go. The file is optional, and so is every field.

```json
{
  "name": "Video Example",
  "api": "https://api.video.example",
  "connect": "https://video.example/enginex"
}
```

`name` is shown to the person, `api` is where the calls below go, and `connect` is the page where the person gives the code.

## Pairing

1. EngineX calls `POST /api/enginex/device/start` with `{ "name": "Study", "os": "Windows", "version": "1.0.0", "specs": { } }`. The server answers `{ "code": "ABCD2345", "secret": "..." }`. The code is for people, so leave out letters that look alike. The secret is long and random.
2. EngineX shows the code and calls `POST /api/enginex/device/wait` with `{ "code", "secret" }` every two seconds. The answer is `{ "waiting": true }` until a signed-in person has given the code on the website, and then `{ "token": "..." }`, once. A code that is too old gets the status 404, and EngineX asks for a new one.
3. All other calls carry `Authorization: Bearer <token>`. The status 401 tells EngineX that it was disconnected.

Limit how many wrong codes a person may try, let a code live for minutes only, and make a token that can do nothing but fetch work.

### Finding EngineX on the same computer

The website can look for EngineX with `GET http://127.0.0.1:<port>/hello` on the ports 47810 to 47819. EngineX answers only the website it was opened for:

```json
{ "app": "enginex", "version": "1.0.0", "name": "Study", "connected": false, "code": "ABCD2345" }
```

The website should show this code and ask the person to compare it with the one in the window of EngineX before it connects them.

## What the computer can do

`specs` says what the computer has and how fast it really is, so a server can choose scenes that suit it. A field that could not be found out is missing.

```json
{
  "processor": "Intel(R) Core(TM) i7-12700H",
  "threads": 20,
  "memoryMb": 16108,
  "freeDiskMb": 210344,
  "scenes": 2,
  "graphics": "Intel(R) Iris(R) Xe Graphics",
  "graphicsHardware": true,
  "webgl2": true,
  "maxTexture": 16384,
  "h264": true,
  "speed": { "flat": 21.4, "webgl": 14.2, "encode": 62.0 }
}
```

`scenes` is how many scenes it draws at once. `graphicsHardware` is false when the processor has to draw 3D by itself, and `h264` says whether a page can play such a video. `speed` was measured with pictures of 1920 x 1080 and says how many of them are finished in a second: `flat` for cards and words, `webgl` for a lit 3D shape, and `encode` for H.264. One browser drew at a time, and a scene uses three of them.

## Work

`POST /api/enginex/device/next` with `{ "about": { "name", "os", "version", "specs" }, "free": 2, "running": ["<id>"] }`. `free` is how many jobs can begin now. The server answers when it has something to say, and after about 20 seconds in any case:

```json
{ "jobs": [{ "id": "<uuid>", "kind": "scene" }], "stop": ["<id>"], "token": null }
```

[JOBS.md](JOBS.md) describes the jobs. `stop` names running jobs that nobody needs any more, and a `token` replaces the old one.

| Call | What it is for |
|---|---|
| `POST /api/enginex/device/jobs/<id>/progress` | `{ "part": 0.4, "words": "rendering on your computer" }` |
| `POST /api/enginex/device/jobs/<id>/done` | `{ "result": { } }`, or `{ "error": "...", "scene": true }`; `scene` is true when the page itself is broken, so no other computer could draw it |
| `GET /api/enginex/device/jobs/<id>/files/<path>` | a file that the page of this job asks for; the server may answer with a redirect, and the token is not sent there |
| `POST /api/enginex/device/bye` | EngineX was closed; its jobs can go to somebody else |

A computer that has not called for a minute is gone, and its jobs should be done elsewhere.
