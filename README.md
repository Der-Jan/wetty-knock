# WeTTY Knock

_Sensitive SSH keys knock before use._

The `rust-v5` preview supports SSH login with a browser-generated key. Open the key icon, create a key, copy its public
key into the target account's `authorized_keys`, then reload the same site in the same browser profile. Sensitive keys
prompt on every login. If no key is available or the server rejects it, OpenSSH can ask for a password.

Set `--ssh-auth=browser-key` with a fixed SSH host and username, one exact HTTPS origin via `--allowed-origin`, and
`--known-hosts` pointing to a mounted trusted file. This mode uses WebSockets. Imported-key login is pending.

### Browser agent forwarding

Enable `--browser-agent-forwarding` or `BROWSER_AGENT_FORWARDING=true` to use the generated key from the remote shell.
Forwarding is off by default. The first server must allow agent forwarding. On the destination account, authorize the
same public key. From the WeTTY terminal, list the forwarded key and connect using its RSA SHA-256 algorithm.

```sh
ssh-add -L
ssh -o PubkeyAcceptedAlgorithms=rsa-sha2-256 user@destination
```

Only approve requests you initiated. **Allow once** signs one authentication request. **Allow until disconnected**
appears for ordinary keys when the browser verifies the SSH session proofs and the signature includes the destination
host key. It covers the same key, username and host-key path until disconnect or reload. Sensitive keys always require
individual approval. The remote SSH client still checks the hostname. Importing keys with `ssh-add` is pending.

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
