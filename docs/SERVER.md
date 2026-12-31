# Servers

Any server can give work to EngineX. EngineX always calls the server. Everything is JSON over `https`, and a problem is answered with a fitting status and `{ "error": "A sentence for the person." }`.

## Where the server is

`GET https://<website>/enginex.json` says where to go. The file is optional, and so is every field.

```json
{
  "api": "https://api.video.example",
  "connect": "https://video.example/enginex"
}
```

`api` is where the calls below go, and `connect` is the page where the person gives the code of `enginex connect`.

## Pairing

EngineX has no server of its own. Your website asks to be connected, and the person allows it in the window of EngineX. The window also shows six numbers, which the person can type on your website instead.

1. Your website finds EngineX with `GET http://127.0.0.1:<port>/hello` on the ports 47810 to 47819. The answer is `{ "app": "enginex", "version": "1.3.0", "connected": false, "pairing": true, "asks": true }`.
2. When `asks` is true, it sends `POST http://127.0.0.1:<port>/ask` without a body. The window of EngineX comes to the front and asks the person, for up to a minute. A refusal has the status 403, 408, 409 or 429 and an `error` for the person. When your website ends the call, the question goes away.

   When `asks` is false or missing, or the person prefers it, your website sends the numbers instead, with `POST http://127.0.0.1:<port>/pair` and `{ "code": "482913" }`, as `application/json`. Wrong numbers are answered with the status 400 and an `error` for the person.
3. EngineX reads `/enginex.json` of the website that asked, which the browser names in `Origin`. It calls `POST /api/enginex/device/start` on your server with `{ "name": "Study", "os": "Windows", "version": "1.1.0", "specs": { } }`, and your server answers `{ "code": "ABCD2345", "secret": "..." }`. The secret is long and random.
4. Your website gets `{ "code": "ABCD2345", "name": "Study" }` as the answer of `/ask` or `/pair`. It gives this code to your server together with the sign-in of the person, in whatever way your website does that.
5. EngineX calls `POST /api/enginex/device/wait` with `{ "code", "secret" }` until your server answers `{ "token": "..." }`, once. Before that the answer is `{ "waiting": true }`, and a code that is too old gets the status 404.
6. All other calls carry `Authorization: Bearer <token>`. The status 401 tells EngineX that it was disconnected, and it shows new numbers.

After that, EngineX answers `/hello` only for your website, and `name` is in the answer too. Your website needs `https`, except on `localhost`. Browsers may ask the person whether it can reach programs on the computer.

### Opening EngineX

The link `enginex://open` on your website opens EngineX, for example when the person closed it by mistake. The browser asks the person first. EngineX then connects by itself, because it remembers your website. A person who already has it open sees its window again. Nothing else in the link is read, and there is no answer: look at your own server to see when the computer is back.

### From another computer

`enginex connect https://video.example` calls `start` at once and shows the code of your server, for a person who signs in somewhere else. Leave out letters that look alike in this code. Your website should have a place to type it.

Limit how many wrong codes a person may try, let a code live for minutes only, and make a token that can do nothing but fetch work.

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

`scenes` is the most scenes it draws at once. `graphicsHardware` is false when the processor has to draw 3D by itself, and `h264` says whether a page can play such a video. `speed` was measured with pictures of 1920 x 1080 and says how many of them are finished in a second: `flat` for cards and words, `webgl` for a lit 3D shape, and `encode` for H.264. One browser drew at a time, and a scene uses up to three of them.

## Work

`POST /api/enginex/device/next` with `{ "about": { "name", "os", "version", "specs" }, "free": 2, "running": ["<id>"] }`. `free` is how many jobs can begin now. EngineX asks for one at a time and looks at its processor, memory and graphics card before each one, so the jobs of several videos can be drawn side by side. Give it the next job of whichever video should go on. The server answers when it has something to say, and after about 20 seconds in any case:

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
