// OpenSSH KnownHostsCommand. Only write a validated known_hosts entry to stdout.
import { createConnection } from 'node:net';
import { hostKey } from '../protocol/hostKey.js';

async function lookup(): Promise<void> {
  const [path, reason, name, type, encoded] = process.argv.slice(2);
  if ((reason !== 'ORDER' && reason !== 'HOSTNAME') || !/^[a-zA-Z0-9.:%_[\]-]+$/.test(name)) {
    throw new Error('Invalid host lookup');
  }
  const offered = reason === 'ORDER' ? '' : hostKey(`${type} ${encoded}`);
  const request = Buffer.from(offered);
  const header = Buffer.alloc(2);
  header.writeUInt16BE(request.length);
  const socket = createConnection(path);
  socket.setTimeout(126000, () => socket.destroy());
  try {
    socket.write(Buffer.concat([header, request]));
    let reply = Buffer.alloc(0);
    for await (const chunk of socket) {
      reply = Buffer.concat([reply, chunk as Buffer]);
      if (reply.length > 8194) throw new Error('Oversized host reply');
    }
    if (reply.length < 2 || reply.readUInt16BE() !== reply.length - 2) throw new Error('Incomplete host reply');
    const trusted = reply.subarray(2).toString('utf8');
    if (offered && trusted !== offered) throw new Error('Host key not approved');
    if (trusted) process.stdout.write(`${name} ${hostKey(trusted)}\n`);
  } finally {
    socket.destroy();
  }
}

void lookup().catch(() => {
  process.exitCode = 1;
});
