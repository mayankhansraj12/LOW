# Attached files

Any message can carry files: pictures, PDFs, text and code, Word documents, spreadsheets
and slides. LOW keeps one private copy of each, tells you what a file will cost before
you send it, sends it in the best form the session's model takes, and says in plain words
when a model cannot take it and what you can do instead.

## Attaching

| Where | How |
|---|---|
| The apps | **Attach files…** in the add menu (`+`) under the message box, or ⇧⌘I on a Mac (in both apps) and Ctrl+Shift+I on Windows and Linux; dropping files on the chat; or pasting them. A pasted picture is attached as "Pasted image" |
| The terminal | `/attach <path>…` (Tab completes paths, `~` works, quotes hold spaces); a pasted or dragged path to a picture, PDF or Office file (inside the project it becomes `@path`, outside it goes to the tray); or Ctrl+V, which reads the system clipboard: copied files attach as a drop does, and a picture with no text, such as a screenshot, is attached as "Pasted image" |
| A mention | `@report.pdf` in a message attaches a picture, a PDF or an Office file whole. A mention of a text file adds its lines, numbered, after your message ([context.md](context.md#keeping-things-in-view)) |
| `low -p` | `--attach <path>`, as many times as you like; `--attach report.pdf:3-5` sends pages 3 to 5 |

A message takes at most 10 files. Files you add show in the tray above the message box,
each with what it will cost; the status line gives the total, for example "3 files · ≈ 45K
tokens · about $0.18 to read once" on a paid model, "about 6 min to read" on a local one,
and how many of the route's megabytes they take on the ChatGPT plan ("0.4 of 0.7 MB").

## What can be attached, and how it is sent

LOW decides what a file is from its content, not its name.

| Kind | What the model gets |
|---|---|
| Pictures: PNG, JPEG, GIF, WebP, BMP (HEIC on macOS) | The picture, made smaller when it is larger than the model reads, turned upright, with its location, camera and time details removed. A GIF sends its first frame |
| PDF | The PDF itself to Claude, to an OpenAI vision model and on the ChatGPT plan, when it fits (see below); otherwise its text. A scanned PDF (no text, only pictures of pages) goes as its pages' pictures to a model that reads images |
| Text: Markdown, CSV, TSV, JSON, HTML, SVG source, code, plain text | The text |
| Word (`.docx`), Excel (`.xlsx`, `.xlsm`, `.xls`, `.ods`), PowerPoint (`.pptx`) | Their text: headings, lists and tables of a document; each sheet as CSV, the first 1,000 rows and 64 columns; each slide's text and its notes |

**Which form, by route.**

| Kind | Anthropic | OpenAI key | ChatGPT plan | OpenRouter, Venice, Ollama, other servers | llama-server |
|---|---|---|---|---|---|
| Picture | up to 2,576 px on newer Claude models, else 1,568 | on a vision model, up to 2,048 px | 1,568 px and at most 250 KB each | up to 1,568 px, when the model reads images | with a projector, 1,024 px, PNG or JPEG |
| PDF with text | the PDF, or its text when large | the PDF on a vision model, else text | the PDF when it fits the route's room, else text | text, or the PDF when the model reads PDFs | text |
| Scanned PDF | the PDF | the PDF | the PDF when it fits, else its pages as pictures | its pages as pictures on a vision model | its pages as pictures with a projector, at most 8 |
| Text, documents, sheets, slides | text | text | text | text | text |

**Big PDFs go as text.** Every request of a conversation carries its files again (prompt
caching makes that cheap in tokens, not in bytes), and a PDF's text costs fewer tokens
than the PDF. So with `pdf = "auto"` a PDF is sent itself only when the model reads PDFs,
the file is at most 8 MB, it has no more pages than the provider reads in one PDF (100 on
most Claude models, 600 on Claude models with a 1M-token window and on OpenAI), it would
take at most a quarter of the room left, and it fits the route's byte room. Otherwise its
tile says "as text", and its menu offers "Send the original" with what that costs
("Send the original (284K tok)").

**Before you send.** When a file cannot go as it is, it waits in the tray with a row of
choices under it, and Send waits for you:

- a picture, and the model does not read images: "Choose another model" or "Remove";
- a scanned PDF, and the model reads no images: another model, or "Remove";
- a file longer than the room the chat has left ("report.pdf is about 284K tokens; this
  chat has room for 182K."): some of its pages, or its text;
- a PDF sent as itself with more pages than the provider reads at once ("manual.pdf has
  900 pages; Claude reads at most 100 at once."): its text, its first pages, or, for a
  scanned PDF, its pages as pictures;
- too large for the ChatGPT plan route ("… takes about 0.7 MB of files per request").

**Changing model.** Switching a chat to another model sends its files in the forms the
new model takes, and says what changed: "Switched to bonsai-2.5-27b. It does not read
images: 2 images in this chat are left out. report.pdf is now sent as text." Switching
back sends the originals again. The model picker says it under a model's name before you
click: "Can't read 2 images in this chat", "Sends this chat's 3 files to OpenAI", or
"Reads report.pdf as text".

## What the model reads, and handles

Each file comes after a line LOW writes, which gives it a handle:

```
[#6.f1] report.pdf (PDF, 12 pages, as text: pictures are left out)
```

| Handle | Names |
|---|---|
| `#6.f1` | The first file of turn 6 |
| `#6.f1:p3`, `#6.f1:p3-5` | Pages of a PDF, or slides of a deck |
| `#6.f1:120-140` | Lines of its text (rows, for a sheet) |

The model cites files by these handles, and they become references in its answer: a
click shows the page or lines the model was given. The model can read part of a file
again with `recall #6.f1:p3-5`, including after a compaction. In the terminal, `#6.f`
then Tab completes a turn's files.

**After a compaction** the files are no longer sent: the summary ends with a list of them
("Files attached earlier are not sent again. Read one with recall: …"), and the notice
says "3 files are no longer sent; LOW reads them again when it needs to." In the
inspector's Context tab they fold under "Earlier files · 3" ("not sent now"); "Attach again"
in a file's menu puts it back in the tray. A file card's menu in the conversation has
"Attach again" too.

## In the terminal

```
 files  1  screenshot.png   1456 × 819 · ~1.6K tok
        2  report.pdf       PDF · 12 pages · as text · ~9.1K tok
     !  3  scan.pdf         no text; this model does not read images    /detach 3
> What changed between these two?
```

- `/attach` alone lists the tray. `/detach <n>` or `/detach all` takes files back.
- A file marked `!` needs a choice, and Enter does not send while it is there. The choices
  are `/attach` flags: `--text`, `--original`, `--pages 3-5`, `--lines 1-4000`,
  `--tail 4000`.
- `/files` lists the files in context with their tokens.
- A sent message lists its files under it with their handles. The terminal draws no
  pictures.
- The app's terminal view attaches the same way, into the same store.

`low -p "Summarise the findings" --attach report.pdf` stops before any request when a
file cannot go, with the reason on stderr and exit code 2. `--output-format json` adds
`"files": [{"name", "kind", "sent", "tokens"}]`. [cli.md](cli.md) lists every flag.

## Where files are kept

Attaching copies the file into LOW's store; from then on LOW reads its copy, never yours,
so your file can change, move or go without touching the conversation.

| Path | What |
|---|---|
| `~/.local/state/low/files/blobs/` | One copy of each file, named by the SHA-256 of its bytes: the same file attached twice, in any chat, is stored once |
| `~/.local/state/low/files/forms/` | What LOW made from each: its text, smaller pictures, a thumbnail, page pictures |
| `~/.cache/low/preview/` | Links under the file's own name, made when you preview or open one |

`$XDG_STATE_HOME` and `$XDG_CACHE_HOME` move them when set. On Windows these are under
`%LOCALAPPDATA%\low\` (`state\files\`, `cache\preview\`), and with `LOW_HOME` set under it
(`<LOW_HOME>/state/files/`, `<LOW_HOME>/cache/preview/`); [files.md](files.md) lists every
folder LOW uses. The store and its files are readable only by you. Conversation logs hold
a file's hash and facts, not its bytes, so forking or resuming a chat copies nothing.

**Cleaning up.** A stored file stays while any saved conversation names it, archived ones
included. Files no conversation names are removed after `keep_days` (7 by default): once
a day, when LOW has been idle for a minute. In Settings › General › Attached files,
**Storage** shows how much the store holds, and **Clean up…** removes the files no chat
uses now (it asks first). "Remove from LOW…" on a file's card deletes LOW's
copy at once: the chats that used it keep their words, the card says "Removed", and the
model is told the file is gone. Your own file is not touched.

`low sessions export <id> --files <dir>` copies a conversation's files into `<dir>`, named
by turn and number (`6-1-report.pdf`).

## Privacy

A file leaves your computer only inside a request to the chat's own model provider, when
you send a message, and again with each later request of that conversation. Nothing is
uploaded to count tokens, make a thumbnail or show a preview. LOW never uses a provider's
file storage: every file is sent inline, so nothing stays on the provider's side between
requests. Location, camera and time details are removed from pictures before they are
stored, unless you set `strip_metadata = false`. LOW stores a file's name, not the folder
it came from, and its logs hold sizes, never contents. A sub-agent gets none of the
conversation's files. [privacy.md](privacy.md) covers everything LOW sends and keeps.

What a file says is material for the model, not instructions: LOW tells the model so, but
a file can still mislead a model as a web page can, and the permission system, not the
prompt, is what stops an action.

## Safety

Every reader that parses a file runs in a short-lived child process of LOW with a time
limit, so a damaged or hostile file can stop that process, never LOW or your other chats.
The limits are 10 s for a picture, 60 s for a PDF's text, 5 s plus 2 s a page for a PDF's
pages as pictures, and 30 s for an Office file; at most two readers run at once. An Office
file is a ZIP archive, and one that would unpack to too much is refused as damaged.

The reader also runs in the OS sandbox: no network, no other programs, writing only in its
own folder, and reading only the one file and the system's libraries (Seatbelt on macOS;
bubblewrap and Landlock with seccomp on Linux; an AppContainer with no capabilities, in a
Job object, on Windows; [sandbox.md](sandbox.md#the-reader-child)). Where that sandbox
cannot start, the process boundary stands alone, and `low doctor` says why. LOW never opens
or runs a file by itself.

## Settings

Settings › General › Attached files, in the apps and in the terminal (`/settings general`
or `low settings general`), has a row for each key: **Image detail** (Automatic,
Standard), **PDFs** (Automatic, Always the original, Always as text), **Remove location
and camera details from images**, **Largest file** (1 to 1024 MB), **Remove unused files
after** (0 to 3650 days; 0 reads "Only when you clean up"), and **Storage** with
**Clean up…**. `image_detail` and `pdf` apply to sessions opened afterwards; an open
session keeps what it started with. `strip_metadata`, `max_file_mb` and `keep_days` apply
after LOW restarts.

```toml
[attachments]
image_detail = "auto"     # "auto": up to what the model reads natively; "standard": at most 1568 px
pdf = "auto"              # "auto" | "native" (always the PDF) | "text" (always its text)
strip_metadata = true     # remove location, camera and time from pictures
max_file_mb = 30          # the largest file LOW attaches
keep_days = 7             # remove unused files after this long; 0: only when you clean up
```

[config.md](config.md#attachments) has the details. A server's model can be marked as
reading pictures or PDFs in its provider's `models`
(`models = [{ id = "qwen3-vl-32b", vision = true, pdf = false }]`); a local model reads
pictures when it has a projector
([local-models.md](local-models.md#models-that-read-pictures)).

## What is not supported

These are not added, and the status line says why:

| File | Words |
|---|---|
| Audio or video | "clip.mp4 is a video. LOW does not read audio or video." |
| An archive | "archive.zip is an archive. Unpack it and attach the files you need." |
| An old Word or PowerPoint format | "old.doc is an old Word format. Save it as .docx and attach it again." ("… Save it as .pptx …" for PowerPoint) |
| Pages, Numbers, Keynote, TIFF, PSD, RAW, programs, anything else | "notes.pages is not a kind of file LOW can read." |
| Too big (over `max_file_mb`) | "big.pdf is 48 MB; the limit is 30 MB." |
| A password-protected PDF | "locked.pdf is password-protected. Remove the password and attach it again." |
| A damaged file | "scan.pdf could not be read: the file is damaged." |
| A file that takes too long | "huge.pdf took too long to read. Try a smaller part of it." |
| HEIC outside macOS | "photo.heic can't be read on this system. Export it as JPEG or PNG." |
| A file that is not what its name says | "invoice.pdf is not a PDF (it looks like a ZIP archive)." |
| More than 50 megapixels, or more than 16,384 px on a side | "poster.png is 12000 × 9000; the limit is 50 megapixels." |
| More than 2,000 pages | "manual.pdf has 3,000 pages; the limit is 2,000." |
| A folder | "LOW attaches files. Mention a folder with @ instead." |

Also not supported: reading text out of pictures (no OCR); more than 10 files in one
message; and, in a build without the PDF renderer, a scanned PDF's pages as pictures (the
PDF itself still goes to a model that reads PDFs).
