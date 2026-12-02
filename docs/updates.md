# Checking for updates

LOW never checks for updates on its own. It asks its releases page only when you click
"Check for updates" in Settings › About, "Check now" in Settings › General, choose
"Check for updates" in the command palette (which opens About and checks), or run
`low update --check` or `low update`.

`[app] check_updates` takes only `"never"`. Any other value is a config error. There is no
schedule to turn on.

## What a check sends

One request, `GET <releases API>/latest`, with:

- `User-Agent: low`, with no version and no OS;
- `Accept: application/vnd.github+json`;
- no cookies, no key and no account.

It gives up after 10 seconds and follows no redirect. LOW reads the release's `tag_name`
and `html_url` and downloads nothing. To update, open the release page and install the new
version yourself, or run `low update` in a terminal, which installs the new `low` after
checking it against the release's `SHA256SUMS` ([install.md](install.md#updating)).

## What it says

| Found | The line under the button |
|---|---|
| A newer release | "LOW 0.2.1 is available." and "Open the release page" |
| The same version, or an older one | "LOW 0.2.0 is the latest version." |
| No answer, or an answer that is not a release | "Could not check: …" with the reason |

Versions are compared as dotted numbers after an optional `v`: `v0.10.0` is newer than
`0.9.3`, and `1.2` is the same as `1.2.0`.

## The releases address

LOW asks `https://api.github.com/repos/mayankhansraj12/LOW/releases/latest`
(`low_core::update::RELEASES_API`). A build without a releases address would disable
both buttons with the reason "LOW has no public address yet." and make no request; the
apps keep that state for hosts that do not say they have one. `low update` also reads
`LOW_API_BASE`, for tests and mirrors ([install.md](install.md#corporate-proxies-and-mirrors)).

## For frontends

`app.check_updates {}` returns `{"current":"0.2.0","latest":"0.2.1","url":"https://…"}`
([bridge-protocol.md](bridge-protocol.md)):

- `latest` is the newer of this version and the release's, so `latest == current` means
  there is nothing newer;
- `latest` and `url` are left out when there is no releases address; `hello`'s
  `has_releases` says whether there is one (true for this LOW; left out when there is
  none, as older hosts do), and the buttons follow it;
- a failed request is the error `io`, with the reason as its message.
