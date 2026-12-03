# Checking for updates

LOW never checks for updates on its own. It asks its releases page only when you:

- click "Check for updates" in Settings › About, or "Check now" beside "Check for updates"
  in Settings › General, in the app;
- choose "Check for updates" in the app's command palette (which opens About and checks);
- press Enter on "Check for updates" under General or About in the terminal's Settings
  (`/settings`, or `low settings general`); `o` then opens the release page when there is
  a newer one;
- run `low update --check` or `low update` ([install.md](install.md#updating)).

`[app] check_updates` takes only `"never"`, its default. Any other value is a config error
([config.md](config.md)). There is no schedule to turn on.

## What a check sends

One request, `GET <releases API>/latest`, with:

- `User-Agent: low`, with no version and no OS;
- `Accept: application/vnd.github+json`;
- no cookies, no key and no account.

It gives up after 10 seconds and follows no redirect. LOW reads the release's `tag_name`
and `html_url` and downloads nothing. It goes through your proxy (`HTTPS_PROXY`, or the
system proxy) like every other request. To update, open the release page and install the
new version yourself, or run `low update` in a terminal, which installs the new `low`
after checking it against the release's `SHA256SUMS` ([install.md](install.md#updating)).
[privacy.md](privacy.md) says what else LOW sends, and where.

## What it says

| Found | The line under the button | `low update --check` |
|---|---|---|
| A newer release | "LOW 0.1.1 is available." and "Open the release page" | "LOW 0.1.1 is available (this is 0.1.0).", the release page, and what to run |
| The same version, or an older one | "LOW 0.1.0 is the latest version." | the same |
| No answer, or an answer that is not a release | "Could not check: …" with the reason | "low: could not check for updates: …", exit status 1 |

Versions are compared as dotted numbers after an optional `v`: `v0.10.0` is newer than
`0.9.3`, and `1.2` is the same as `1.2.0`. A suffix such as `-beta.1` is not compared, so
`0.3.0-beta.1` and `0.3.0` count as the same version. A tag that does not start with a
number (after the `v`) is not a release.

## The releases address

LOW asks `https://api.github.com/repos/mayankhansraj12/LOW/releases/latest`
(`low_core::update::RELEASES_API`). A build without a releases address disables both
buttons with the reason "LOW has no public address yet." and makes no request; the apps
keep that state for hosts that do not say they have one. `low update` also reads
`LOW_API_BASE` and `LOW_RELEASES_BASE`, for tests and mirrors
([install.md](install.md#corporate-proxies-and-mirrors)); "Check for updates" in Settings
does not.

## For frontends

`app.check_updates {}` returns `{"current":"0.1.0","latest":"0.1.1","url":"https://…"}`
([bridge-protocol.md](bridge-protocol.md)):

- `latest` is the newer of this version and the release's, so `latest == current` means
  there is nothing newer;
- `latest` and `url` are left out when there is no releases address; `hello`'s
  `has_releases` says whether there is one (true for this LOW; left out when there is
  none, as older hosts do), and the buttons follow it;
- a failed request is the error `io`, with the reason as its message.
