# Dockerized Version

WeTTY can be run from a container to ssh to a remote host or the host system. This is handy for quick deployments. Just
modify `compose.yaml` for your host and run:

```sh
$ docker compose up -d
```

This will start 2 containers, one will be WeTTY container running ssh client the other will be a container running ssh
server.

Visit <http://localhost:3000/wetty/> in your browser, or <http://wetty.com/wetty/> through the nginx container once
`wetty.com` resolves to your machine.

The default username is `term` and the password is `term`, if you did not modify `SSHHOST`

In the docker version all flags can be accessed as environment variables such as `SSHHOST` or `SSHPORT`.

If you don't want to build the image yourself, remove the `build:` block.

If you wish to use the WeTTY container in prod just modify the WeTTY container to have `SSHHOST` point to the server you
want to ssh to and remove the ssh server container.

## Test clipboard images in the container

For an isolated test instance built from this branch, set `WETTY_CLIPBOARD_TEST=1` in the container environment and
connect over WebSocket. The probe is off by default. Keep the instance access-controlled. A client can upload as soon
as its WebSocket opens, before SSH authentication. Use a private, size-limited tmpfs for `/tmp`.

Focus the terminal and use the browser's regular Paste command with a screenshot. On macOS, use Cmd+V.
The confirmation shows the container path and byte count. Check the file while the tab is still connected:

```sh
docker compose exec wetty sh -c 'ls -l /tmp/wetty-clipboard-*'
```

The probe accepts one PNG or JPEG per paste, up to 5 MiB. It checks the file signature without decoding the image.
Up to four sessions can hold images at once. Each successful paste replaces that session's previous image.
Closing the WebSocket removes its file. The probe sends neither the image nor its path to the SSH host.
