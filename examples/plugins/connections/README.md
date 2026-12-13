# Connections, an example plugin

Shows the host APIs that keep talking after a call returns:

- `ask-ai` (`view`): `useAI` asks the model the user chose for extensions in Settings › AI
  (the on-device model unless they picked a provider) and renders the answer as it arrives.
  Needs the `ai` capability; the first run asks whether the plugin may use the model.
- `echo-chat` (`view`): a `WebSocket` to `wss://echo.websocket.org`, open while the view
  shows. Type in the search field and press ↵ to send; the server sends it back. Needs
  `network` for the host, like `fetch`.
- `gitlab-projects` (`view`): an `OAuthClient` for `gitlab.com`. The first time, Spellbar
  opens GitLab's sign-in page in the browser, receives the answer on
  `http://127.0.0.1:<port>/oauth/callback`, and keeps the tokens in the system's keychain;
  later runs reuse and refresh them. Needs the `oauth` capability for `gitlab.com` and
  `network` for its API.

To try the GitLab command, create an application in GitLab (User Settings › Applications)
that is not confidential, with the scope `read_api` and the redirect URI
`http://127.0.0.1/oauth/callback`, and put its ID in the plugin's preference. The port of
the redirect changes with every sign-in, so the provider has to accept any port on the
loopback address, as RFC 8252 §7.3 asks of providers; this example has been tried against the
mock app only, not against gitlab.com.

The tests (`pnpm --filter spellbar-example-connections test`) run each command against the
mock app of `@spellbar/api/testing`, which plays the model, the echo server and the sign-in.

Load it like the [Hello](../hello/README.md) example, or run
`pnpm --filter spellbar-example-connections dev` while Spellbar runs.
