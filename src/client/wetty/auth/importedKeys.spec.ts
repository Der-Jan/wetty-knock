import assert from 'node:assert/strict';
import { generateKeyPairSync, verify } from 'node:crypto';
import { IDBFactory } from 'fake-indexeddb';
import { JSDOM } from 'jsdom';
import 'mocha';
import { fields, Reader, sshString } from '../../../protocol/browserAgent';
import { boundAuth } from '../../../protocol/sessionBinding.test-utils';
import {
  editImportedKey,
  listImportedKeys,
  prepareImportedKey,
  saveImportedKey,
  signImportedKey,
} from './importedKeys';
import { loginAgent } from './login';

function fixture(rsa = false) {
  const pair = rsa ? generateKeyPairSync('rsa', { modulusLength: 2048 }) : generateKeyPairSync('ed25519');
  const jwk = pair.privateKey.export({ format: 'jwk' });
  const decode = (name: string): Uint8Array => Buffer.from(String(fields(jwk)[name]), 'base64url');
  const integer = (name: string): Uint8Array => {
    const value = decode(name);
    return sshString(value[0] >= 128 ? new Uint8Array([0, ...value]) : value);
  };
  const packet = new Uint8Array([
    17,
    ...sshString(rsa ? 'ssh-rsa' : 'ssh-ed25519'),
    ...(rsa
      ? ['n', 'e', 'd', 'qi', 'p', 'q'].flatMap((name) => [...integer(name)])
      : [...sshString(decode('x')), ...sshString(new Uint8Array([...decode('d'), ...decode('x')]))]),
    ...sshString('import test'),
  ]);
  return { ...pair, packet };
}
describe('Imported SSH key storage', function importedSuite() {
  this.timeout(10000);
  let original: IDBFactory;
  beforeEach(() => {
    original = globalThis.indexedDB;
    globalThis.indexedDB = new IDBFactory();
  });
  afterEach(() => {
    globalThis.indexedDB = original;
  });
  it('should persist a non-extractable Ed25519 key and verify signatures after reload', async () => {
    const source = fixture();
    const key = await prepareImportedKey(source.packet);
    await saveImportedKey(key, new AbortController().signal);
    const [loaded] = await listImportedKeys();
    const privateKey = loaded.keys['ssh-ed25519'];
    assert(privateKey);
    assert.equal(privateKey.extractable, false);
    await assert.rejects(crypto.subtle.exportKey('jwk', privateKey));
    const data = new Uint8Array([1, 2, 3]);
    assert(verify(null, data, source.publicKey, await signImportedKey(loaded, 'ssh-ed25519', data)));
  });
  it('should support both SHA-256 and SHA-512 for imported RSA keys', async () => {
    const source = fixture(true);
    const key = await prepareImportedKey(source.packet);
    await saveImportedKey(key, new AbortController().signal);
    const [loaded] = await listImportedKeys();
    await Promise.all(
      (['rsa-sha2-256', 'rsa-sha2-512'] as const).map(async (algorithm) => {
        const privateKey = loaded.keys[algorithm];
        assert(privateKey);
        assert.equal(privateKey.extractable, false);
        await assert.rejects(crypto.subtle.exportKey('jwk', privateKey));
        const data = new Uint8Array([4, 5, 6]);
        assert(
          verify(
            algorithm === 'rsa-sha2-256' ? 'RSA-SHA256' : 'RSA-SHA512',
            data,
            source.publicKey,
            await signImportedKey(loaded, algorithm, data),
          ),
        );
      }),
    );
  });
  it('should reject constraints, truncated packets and inconsistent private material', async () => {
    const source = fixture();
    const constrained = source.packet.slice();
    constrained[0] = 25;
    const inconsistent = source.packet.slice();
    inconsistent[60] = (inconsistent[60] + 1) % 256;
    await assert.rejects(prepareImportedKey(constrained));
    await assert.rejects(prepareImportedKey(source.packet.slice(0, 10)));
    await assert.rejects(prepareImportedKey(inconsistent));
    assert.equal((await listImportedKeys()).length, 0);
  });
  it('should refuse storage after cancellation and deduplicate repeated imports', async () => {
    const key = await prepareImportedKey(fixture().packet);
    const controller = new AbortController();
    controller.abort();
    await assert.rejects(saveImportedKey(key, controller.signal));
    await Promise.all([
      saveImportedKey(key, new AbortController().signal),
      saveImportedKey(key, new AbortController().signal),
    ]);
    assert.equal((await listImportedKeys()).length, 1);
  });
  it('preserves sensitivity on reimport and rejects stale removal after a policy change', async () => {
    const key = await prepareImportedKey(fixture().packet);
    const { signal } = new AbortController();
    await saveImportedKey(key, signal);
    const [before] = await listImportedKeys();
    await editImportedKey(key.blob, before.revision, true);
    await saveImportedKey(key, signal);
    const [after] = await listImportedKeys();
    assert.equal(after.sensitive, true);
    await assert.rejects(editImportedKey(key.blob, before.revision, 'remove'));
    await editImportedKey(key.blob, after.revision, 'remove');
    assert.deepEqual(await listImportedKeys(), []);
  });
  it('should enforce the persistent key limit across concurrent transactions', async () => {
    const keys = await Promise.all(Array.from({ length: 9 }, () => prepareImportedKey(fixture().packet)));
    const results = await Promise.allSettled(keys.map((key) => saveImportedKey(key, new AbortController().signal)));
    assert.equal(results.filter((result) => result.status === 'fulfilled').length, 8);
    assert.equal((await listImportedKeys()).length, 8);
  });
});

describe('Imported keys over the WebSocket agent', () => {
  const original = { document: globalThis.document, indexedDB: globalThis.indexedDB };
  let dom: JSDOM;
  let controller: AbortController;
  let agent: ReturnType<typeof loginAgent>;
  let replies: Buffer[];
  function nextDialog() {
    return new Promise<void>((resolve) => {
      dom.window.HTMLDialogElement.prototype.showModal = resolve;
    });
  }
  beforeEach(() => {
    dom = new JSDOM('<!doctype html><body></body>');
    globalThis.document = dom.window.document;
    globalThis.indexedDB = new IDBFactory();
    dom.window.HTMLDialogElement.prototype.close = () => undefined;
    controller = new AbortController();
    replies = [];
    agent = loginAgent((message) => {
      const { packet } = JSON.parse(message) as { packet: string };
      replies.push(Buffer.from(packet, 'base64'));
    }, controller.signal);
  });
  afterEach(() => {
    controller.abort();
    dom.window.close();
    Object.assign(globalThis, original);
  });
  function send(packet: Uint8Array, connection = 0) {
    return agent(
      JSON.stringify({
        type: connection ? 'ssh-forward' : 'ssh-login',
        connection,
        host: 'test',
        port: 22,
        user: 'git',
        packet: Buffer.from(packet).toString('base64'),
      }),
    );
  }
  it('only accepts imports on forwarded sockets and cancels pending approval on close', async () => {
    const { packet } = fixture();
    await send(packet);
    assert.deepEqual(replies[0], Buffer.from([5]));
    const shown = nextDialog();
    const pending = send(packet, 1);
    await shown;
    assert.match(document.body.textContent, /import test/);
    await agent(JSON.stringify({ type: 'ssh-forward-close', connection: 1 }));
    await pending;
    assert.deepEqual(replies[1], Buffer.from([5]));
    assert.equal(document.querySelector('dialog'), null);
    assert.deepEqual(await listImportedKeys(), []);
  });
  it('requires one-use approval for imported-only login and signs the original authentication data', async () => {
    const source = fixture();
    const key = await prepareImportedKey(source.packet);
    await saveImportedKey(key, controller.signal);
    await send(new Uint8Array([11]));
    const list = new Reader(replies[0]);
    assert.equal(list.byte(), 12);
    assert.equal(list.uint32(), 1);
    assert.deepEqual(list.string(), key.blob);
    const data = boundAuth(key.blob, undefined, undefined, 'git', 'ssh-ed25519');
    const shown = nextDialog();
    const pending = send(new Uint8Array([13, ...sshString(key.blob), ...sshString(data), 0, 0, 0, 0]));
    await shown;
    const buttons = Array.from(document.querySelectorAll('button'));
    assert.deepEqual(
      buttons.map((button) => button.textContent),
      ['Deny', 'Allow once'],
    );
    buttons[1].click();
    await pending;
    const response = new Reader(replies[1]);
    assert.equal(response.byte(), 14);
    const signature = new Reader(response.string());
    assert.equal(signature.text(), 'ssh-ed25519');
    assert.ok(verify(null, data, source.publicKey, signature.string()));
  });
});
