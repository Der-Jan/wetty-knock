import {
  BROWSER_KEY_SCOPE,
  checkUserAuth,
  equalBytes,
  fields,
  publicBlob,
  Reader,
  sshString,
} from '../../../protocol/browserAgent';
import { keyFingerprint } from '../../../protocol/importedKeys';
import { promptAgentChoice } from './approvalPrompt';
import { generatedKeyInfo, loadSshKey } from './keys';

const failure = new Uint8Array([5]);

/** One identity offer and at most one SSH authentication signature per WebSocket. */
export function loginAgent(send: (message: string) => void, signal: AbortSignal) {
  let phase: 'new' | 'offered' | 'done' = 'new';
  let identity: { user: string; destination: string; publicKey: string } | undefined;

  async function respond(message: string): Promise<Uint8Array> {
    const request = fields(JSON.parse(message));
    if (request.type !== 'ssh-login' || typeof request.packet !== 'string' || request.packet.length > 90000) {
      return failure;
    }
    const packet = Uint8Array.from(atob(request.packet), (char) => char.charCodeAt(0));
    const reader = new Reader(packet);
    const operation = reader.byte();
    if (phase === 'new' && operation === 11) {
      phase = 'done';
      reader.end();
      const { user, host, port } = request;
      if (typeof user !== 'string' || typeof host !== 'string' || typeof port !== 'number') return failure;
      const info = await generatedKeyInfo();
      if (!info) return new Uint8Array([12, 0, 0, 0, 0]);
      identity = { user, destination: `${user}@${host}:${String(port)}`, publicKey: info.publicKey };
      phase = 'offered';
      return new Uint8Array([12, 0, 0, 0, 1, ...sshString(publicBlob(info.publicKey)), ...sshString('WeTTY Knock')]);
    }

    if (phase !== 'offered' || !identity || operation !== 13) return failure;
    phase = 'done';
    const blob = reader.string();
    const data = reader.string();
    const flags = reader.uint32();
    reader.end();
    if (flags !== 2 || !equalBytes(blob, publicBlob(identity.publicKey))) return failure;
    checkUserAuth(data, identity.user, blob);
    const info = await generatedKeyInfo();
    if (info?.publicKey !== identity.publicKey) return failure;
    if (
      info.sensitive &&
      !(await promptAgentChoice(
        'Sensitive SSH key',
        `Sign in to ${identity.destination} with ${await keyFingerprint(blob)}?`,
        'Allow once',
        signal,
        false,
        true,
      ))
    ) {
      return failure;
    }
    signal.throwIfAborted();
    const key = await loadSshKey(BROWSER_KEY_SCOPE, indexedDB, false);
    if ((await key.publicKey()) !== identity.publicKey) return failure;
    const signature = await key.sign(data);
    const latest = await generatedKeyInfo();
    if (
      latest?.publicKey !== identity.publicKey ||
      latest.revision !== info.revision ||
      latest.sensitive !== info.sensitive
    ) {
      return failure;
    }
    const result = new Uint8Array([...sshString('rsa-sha2-256'), ...sshString(signature)]);
    return new Uint8Array([14, ...sshString(result)]);
  }

  return async (message: string): Promise<void> => {
    const packet = await respond(message).catch(() => failure);
    if (!signal.aborted) send(JSON.stringify({ type: 'ssh-login', packet: btoa(String.fromCharCode(...packet)) }));
  };
}
