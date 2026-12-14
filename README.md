# WeTTY Knock

_Sensitive SSH keys knock before use._

The `rust-v5` preview supports SSH login with a browser-generated key. Open the key icon, create a key, copy its public
key into the target account's `authorized_keys`, then reload the same site in the same browser profile. Sensitive keys
prompt on every login. If no key is available or the server rejects it, OpenSSH can ask for a password.

Set `--ssh-auth=browser-key` with a fixed SSH host and username, one exact HTTPS origin via `--allowed-origin`, and
`--known-hosts` pointing to a mounted trusted file. This mode uses WebSockets. Agent forwarding and imported-key login
are pending.

**Upstream project:** [WeTTY](https://github.com/butlerx/wetty), originally created by
[Krishna Srinivas](https://github.com/krishnasrinivas) and maintained by [Cian Butler](https://github.com/butlerx).

## Testing the Rust preview

Use `ghcr.io/der-jan/wetty-knock:rust-v5-preview` on a Linux AMD64 test server. The
[Traefik Compose example](containers/compose.traefik.yaml) uses that image. Set the SSH target and allowed browser
origin for your test server. A TLS deployment needs the HTTPS origin.

The [root Compose example](compose.yaml) includes a demo SSH server and an NGINX proxy. It also exposes WeTTY directly
at `http://localhost:3000/wetty/` for a local test.

See the [migration assessment](docs/rust-migration.md) for the browser SSH port and the
[development guide](docs/development.md) to build from source.

## License

Copyright © 2019 [Cian Butler](https://github.com/butlerx). This project is [MIT](LICENSE) licensed.
