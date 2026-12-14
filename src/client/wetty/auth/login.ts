import {
  BROWSER_KEY_SCOPE,
  checkUserAuth,
  equalBytes,
  fields,
  publicBlob,
  Reader,
  sshString,
} from '../../../protocol/browserAgent';
import { checkForwardedAuth } from '../../../protocol/forwardedAuth';
import { keyFingerprint } from '../../../protocol/importedKeys';
import { promptAgentChoice } from './approvalPrompt';
import { promptForwardSign } from './forwardPrompt';
import { ForwardedApprovals } from './forwardedApprovals';
import { generatedKeyInfo, loadSshKey } from './keys';

const failure = new Uint8Array([5]);

/** Allow one initial login and mediate onward signatures for this WebSocket. */
export function loginAgent(send: (message: string) => void, signal: AbortSignal) {
  const approvals = new ForwardedApprovals(signal);
  let signing = false;
  let phase: 'new' | 'offered' | 'done' = 'new';
  let identity: { user: string; destination: string; publicKey: string } | undefined;

  async function respond(request: Record<string, unknown>, connection: string | undefined): Promise<Uint8Array> {
    if (typeof request.packet !== 'string' || request.packet.length > 90000) {
      return failure;
    }
    const packet = Uint8Array.from(atob(request.packet), (char) => char.charCodeAt(0));
    const reader = new Reader(packet);
    const operation = reader.byte();
    if (connection && operation === 27) {
      await approvals.bind(connection, packet);
      return new Uint8Array([6]);
    }
    if (connection && operation === 11) {
      reader.end();
      approvals.assertCurrent(connection);
      if (!identity || (await generatedKeyInfo())?.publicKey !== identity.publicKey) {
        return new Uint8Array([12, 0, 0, 0, 0]);
      }
      return identities(identity.publicKey);
    }
    if (!connection && phase === 'new' && operation === 11) {
      phase = 'done';
      reader.end();
      const { user, host, port } = request;
      if (typeof user !== 'string' || typeof host !== 'string' || typeof port !== 'number') return failure;
      const info = await generatedKeyInfo();
      if (!info) return new Uint8Array([12, 0, 0, 0, 0]);
      identity = { user, destination: `${user}@${host}:${String(port)}`, publicKey: info.publicKey };
      phase = 'offered';
      return identities(info.publicKey);
    }

    if ((!connection && phase !== 'offered') || !identity || operation !== 13 || signing) return failure;
    if (!connection) phase = 'done';
    signing = true;
    try {
      return await sign(reader, connection, identity);
    } finally {
      signing = false;
    }
  }

  async function sign(
    reader: Reader,
    connection: string | undefined,
    target: { user: string; destination: string; publicKey: string },
  ): Promise<Uint8Array> {
    const blob = reader.string();
    const data = reader.string();
    const flags = reader.uint32();
    reader.end();
    if (flags !== 2 || !equalBytes(blob, publicBlob(target.publicKey))) return failure;
    if (!connection) checkUserAuth(data, target.user, blob);
    const info = await generatedKeyInfo();
    if (info?.publicKey !== target.publicKey) return failure;
    if (connection) {
      const user = checkForwardedAuth(data, blob);
      const label = info.sensitive ? `${user} (key ${await keyFingerprint(blob)})` : user;
      await approvals.approve(
        connection,
        data,
        blob,
        'rsa-sha2-256',
        promptForwardSign,
        label,
        info.sensitive,
        info.revision,
      );
    } else if (
      info.sensitive &&
      !(await promptAgentChoice(
        'Sensitive SSH key',
        `Sign in to ${target.destination} with ${await keyFingerprint(blob)}?`,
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
    if ((await key.publicKey()) !== target.publicKey) return failure;
    approvals.assertCurrent(connection);
    const signature = await key.sign(data);
    const latest = await generatedKeyInfo();
    if (
      latest?.publicKey !== target.publicKey ||
      latest.revision !== info.revision ||
      latest.sensitive !== info.sensitive
    ) {
      return failure;
    }
    approvals.assertCurrent(connection);
    const result = new Uint8Array([...sshString('rsa-sha2-256'), ...sshString(signature)]);
    return new Uint8Array([14, ...sshString(result)]);
  }

  return async (message: string): Promise<void> => {
    let request: Record<string, unknown>;
    try {
      request = fields(JSON.parse(message));
    } catch {
      return;
    }
    const { type, id, connection } = request;
    const forwarded = type === 'ssh-forward' || type === 'ssh-forward-close';
    if (forwarded) {
      if (typeof connection !== 'number' || !Number.isSafeInteger(connection) || connection <= 0) return;
      if (type === 'ssh-forward-close') {
        approvals.close(String(connection));
        return;
      }
    } else if (type !== 'ssh-login') return;
    const packet = await respond(request, forwarded ? String(connection) : undefined).catch(() => failure);
    if (!signal.aborted) send(JSON.stringify({ type, id, connection, packet: btoa(String.fromCharCode(...packet)) }));
  };
}

function identities(publicKey: string): Uint8Array {
  return new Uint8Array([12, 0, 0, 0, 1, ...sshString(publicBlob(publicKey)), ...sshString('WeTTY Knock')]);
}
