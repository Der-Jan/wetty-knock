import { expect } from 'chai';
import { IDBFactory } from 'fake-indexeddb';
import 'mocha';
import { BROWSER_KEY_SCOPE, publicBlob, Reader, sshString } from '../../../protocol/browserAgent';
import { loadSshKey } from './keys';
import { loginAgent } from './login';

describe('WebSocket browser-key login', () => {
  it('signs once for the configured username and refuses replay or a different user', async function login() {
    this.timeout(30000);
    const previous = globalThis.indexedDB;
    Object.assign(globalThis, { indexedDB: new IDBFactory() });
    try {
      const key = await loadSshKey(BROWSER_KEY_SCOPE);
      const blob = publicBlob(await key.publicKey());
      const replies: Uint8Array[] = [];
      const send = (text: string) => {
        const { packet } = JSON.parse(text) as { packet: string };
        replies.push(Buffer.from(packet, 'base64'));
      };
      const message = (packet: number[]) =>
        JSON.stringify({
          type: 'ssh-login',
          user: 'alice',
          host: 'test',
          port: 22,
          packet: Buffer.from(packet).toString('base64'),
        });
      const data = new Uint8Array([
        ...sshString(new Uint8Array(32)),
        50,
        ...sshString('alice'),
        ...sshString('ssh-connection'),
        ...sshString('publickey'),
        1,
        ...sshString('rsa-sha2-256'),
        ...sshString(blob),
      ]);
      const sign = message([13, ...sshString(blob), ...sshString(data), 0, 0, 0, 2]);
      const agent = loginAgent(send, new AbortController().signal);
      await agent(message([11]));
      await agent(sign);
      const response = new Reader(replies[1]);
      expect(response.byte()).to.equal(14);
      const signature = new Reader(response.string());
      expect(signature.text()).to.equal('rsa-sha2-256');
      expect(await key.verify(data, signature.string())).to.equal(true);
      await agent(sign);
      expect(Array.from(replies[2])).to.deep.equal([5]);
      const other = loginAgent(send, new AbortController().signal);
      await other(message([11]).replace('alice', 'bob'));
      await other(sign);
      expect(Array.from(replies[4])).to.deep.equal([5]);
    } finally {
      Object.assign(globalThis, { indexedDB: previous });
    }
  });
});
