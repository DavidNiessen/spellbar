# Security policy

Spellbar runs with your user's permissions, reads your files and clipboard, runs plugins and
scripts, and updates itself. We take reports about any of that seriously and are grateful
for them.

## Reporting a vulnerability

Please **do not open a public issue** for a security problem. Report it privately through
GitHub:

1. Go to the repository's **Security** tab and choose
   [**Report a vulnerability**](https://github.com/DavidNiessen/spellbar/security/advisories/new).
2. Describe the problem, the affected version and platform, and the steps or a proof of
   concept that shows it. Say what an attacker needs (a malicious plugin, a crafted link, a
   file on disk, a network position…) and what they gain.

Only the maintainers can see the report. You can expect:

- an acknowledgement within **5 working days**;
- an assessment, and a plan or a fix, within **30 days** for confirmed issues, and a note if
  it takes longer;
- a GitHub security advisory and a CVE where it applies, published with the fixed release.
  We credit you in it unless you prefer not to be named.

Please give us a reasonable time to ship a fix before you disclose the problem publicly, and
do not test against other people's computers or data.

## Supported versions

Spellbar is released from `master`, and fixes go into the next release. Only the newest
release receives security fixes; the app updates itself, so please update before reporting.

| Version | Supported |
| --- | --- |
| The latest release | Yes |
| Older releases | No |
| Unreleased builds from `master` | Best effort: report it, it will be fixed before the next release |

Plugins and themes in the official marketplace are fixed in their own next version; the
marketplace can also withdraw a version. Plugins in other marketplaces are maintained by
their authors; report problems in them to the author, and to us when Spellbar's sandbox
should have stopped them.

## Scope

What matters most to us, roughly in order:

- **The plugin sandbox and capability broker.** Plugins run in QuickJS in the
  `spellbar-plugin-host` sidecar and can only do what their manifest declares and the user
  granted (`crates/spellbar-broker`). A plugin that reads files, runs programs, reaches hosts,
  reads the clipboard or selected text, or touches another plugin's data without the
  capability, escapes the sandbox, or keeps a permission after it was revoked, is in scope.
  So is a way to make the permission prompt, the install dialog or the privacy dashboard
  show something other than what happens.
- **Marketplace and package integrity.** The official catalogue and its packages are signed
  (minisign, Ed25519) and pinned by hash; added marketplaces are pinned to commits. Installing
  or updating a package that was tampered with, downgrading one, or widening its capabilities
  without asking again is in scope.
- **App updates.** Updates come from this repository's GitHub releases and are checked
  against the updater's public key built into the app. Anything that installs an unsigned or
  mismatched update, or abuses the installer, is in scope.
- **Links and the command line.** `spellbar://` links (and the `glinto://` alias) and the
  control socket the `spellbar` command uses must not run commands, scripts or plugin
  actions without the confirmation the [deep links guide](docs/guide/deep-links.md) describes,
  and the socket must not be reachable by other users.
- **Local data.** Clipboard history is encrypted at rest with a key in the system credential
  store; plugin passwords and provider API keys live in the credential store. Reading them
  without that access, or leaking them into logs, files, the audit log or a network request,
  is in scope.
- **AI and MCP.** The AI sidecar, tool calling with approvals, external providers (which must
  be marked when data leaves the computer) and the local MCP server (off by default, bound to
  127.0.0.1, token and per-client approval). A tool call that runs without the approval its
  policy needs, or a way to reach the MCP server from another user or another computer, is
  in scope.
- **Webviews.** Script injection into the bar, settings, chat or widget windows, a way around
  the content security policy, or a widget canvas that reaches the app's commands.
- **The website and the release pipeline**, such as a workflow that runs untrusted code with
  secrets.

Out of scope: problems that need an attacker who already runs code as your user outside
Spellbar's sandbox; a plugin doing what its granted capabilities allow; script commands you
wrote or installed yourself doing what they say; missing hardening without a concrete
attack; denial of service by a plugin you installed using up its own memory or time limits;
and vulnerabilities in dependencies that Spellbar does not reach (report those upstream, but
tell us if Spellbar is affected).

## Privacy

Spellbar has no server and no telemetry. [The privacy guide](docs/guide/privacy.md) lists
every network request the app makes. Anything that sends data elsewhere without the user
turning it on is a security issue for us, not just a bug.
