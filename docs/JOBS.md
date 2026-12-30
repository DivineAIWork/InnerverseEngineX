# Jobs

A server gives EngineX its work as JSON. There are three kinds. Every job has an `id` (a UUID) and a `kind`, and a `name` that is shown to the person at the computer. Every link is `https`. A sound may also be a path such as `/sounds/click.mp3`, which is a public file on the server itself.

## The page

```json
{
  "html": "<!doctype html>...",
  "project": "summer",
  "query": "quality=high",
  "shared": ["/lib/"],
  "api": "enginex"
}
```

- `html` is the whole page. Every `{{files}}` in it becomes the address where the files of the job begin, so `<img src="{{files}}photo.jpg">` asks the server for the file `photo.jpg` of this job.
- `project` is optional. The files can then also be found at `/p/<project>/files/`, for scripts that make such addresses by themselves.
- `query` comes after the `?` of the page's address.
- `shared` names the beginnings of paths, such as `/lib/`, that pages may load from the server itself. They are kept for a while and shared by all scenes. Every other path is refused.
- `api` is the name of the page's own object. It has `ready` (a promise), `seek(t)` and, when something is wrong, `error`. The name is `enginex` when it is not there.

## `scene`: a scene as a video file

| Field | What it is |
|---|---|
| `page` | see above |
| `width`, `height`, `fps`, `frames` | the size, the pictures per second, and how many pictures |
| `start`, `step` | the first picture and how far each one is from the last, counted in pictures of the page; 0 and 1 when they are not there |
| `crf`, `preset` | for x264; 18 and `medium` when they are not there |
| `sound` | a link to a sound for this one file |
| `key` | a name that is different for every different scene, at most 180 characters; EngineX keeps the file under it for the video |
| `upload` | a link that takes the file with `PUT` |

The result has `frames`, `bytes` and `renderSeconds`.

## `stills`: a few pictures of a scene

| Field | What it is |
|---|---|
| `page`, `width`, `height` | as above |
| `times` | the moments, in seconds |
| `scale` | the size of the pictures, 0.35 when it is not there |
| `check` | JavaScript that is run at every moment and gives a list of texts, such as faults it found in the layout |
| `seconds` | the length of the scene, so that `check` also runs between the moments |
| `after` | JavaScript that is run once at the end |

The result has `frames`, a list of `{ "t": 1, "jpeg": "<base64>", "issues": [...] }`, and `report`, which is what `after` gave.

## `video`: scenes put together

| Field | What it is |
|---|---|
| `scenes` | a list of `{ "key": "...", "url": "..." }`; the file is loaded only when EngineX did not process the scene itself |
| `seconds` | the length of the video |
| `sound` | the sound, as in [VIDEO-FILE.md](VIDEO-FILE.md#sound), with links |
| `cover` | a link to a JPEG or PNG |
| `upload` | a link that takes the video |
| `soundUpload` | a link that takes the mixed sound as a WAV |

All scenes need the same size and the same pictures per second. The result has `frames`, `seconds`, `bytes`, `cover` (whether the picture was put in) and `mix` (what was measured in the sound).
