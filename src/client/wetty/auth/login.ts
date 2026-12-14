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
import { keyFingerprint, signatureAlgorithm } from '../../../protocol/importedKeys';
import { promptAgentAction, promptAgentChoice } from './approvalPrompt';
import { promptForwardSign } from './forwardPrompt';
import { ForwardedApprovals } from './forwardedApprovals';
import { listImportedKeys, prepareImportedKey, saveImportedKey, signImportedKey } from './importedKeys';
import { generatedKeyInfo, loadSshKey } from './keys';

const failure = new Uint8Array([5]);

/** Allow one initial login and mediate onward signatures for this WebSocket. */
export function loginAgent(send: (message: string) => void, signal: AbortSignal) {
  const approvals = new ForwardedApprovals(signal);
  let busy = false;
  let phase: 'new' | 'offered' | 'done' = 'new';
  let target: { user: string; destination: string; offered: Uint8Array[] } | undefined;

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
    if (operation === 11) {
      reader.end();
      if (connection) {
        approvals.assertCurrent(connection);
        return identities(await availableKeys());
      }
      if (phase !== 'new') return failure;
      phase = 'done';
      const { user, host, port } = request;
      if (typeof user !== 'string' || typeof host !== 'string' || typeof port !== 'number') return failure;
      const keys = await availableKeys();
      target = { user, destination: `${user}@${host}:${String(port)}`, offered: keys.map((key) => key.blob) };
      phase = 'offered';
      return identities(keys);
    }

    if (busy) {
      packet.fill(0);
      return failure;
    }
    busy = true;
    try {
      if (connection && operation === 17) {
        return await importKey(packet, approvals.connectionSignal(connection));
      }
      if ((!connection && phase !== 'offered') || !target || operation !== 13) return failure;
      if (!connection) phase = 'done';
      return await sign(reader, connection, target);
    } finally {
      if (operation === 17) packet.fill(0);
      busy = false;
    }
  }

  async function sign(
    reader: Reader,
    connection: string | undefined,
    login: { user: string; destination: string; offered: Uint8Array[] },
  ): Promise<Uint8Array> {
    const blob = reader.string();
    const data = reader.string();
    const algorithm = signatureAlgorithm(blob, reader.uint32());
    reader.end();
    if (!connection && !login.offered.some((key) => equalBytes(key, blob))) return failure;
    const user = connection
      ? checkForwardedAuth(data, blob, algorithm)
      : checkUserAuth(data, login.user, blob, algorithm);
    const info = (await availableKeys()).find((key) => equalBytes(key.blob, blob));
    if (!info || (!info.imported && algorithm !== 'rsa-sha2-256')) return failure;
    const fingerprint = await keyFingerprint(blob);
    if (connection) {
      await approvals.approve(
        connection,
        data,
        blob,
        algorithm,
        promptForwardSign,
        `${user} (key ${fingerprint})`,
        info.sensitive,
        info.revision,
      );
    } else if (info.imported || info.sensitive) {
      const accepted = await promptAgentChoice(
        info.sensitive ? 'Sensitive SSH key' : 'Use imported SSH key for login?',
        `Sign in to ${login.destination} with ${fingerprint}?`,
        'Allow once',
        signal,
        false,
        info.sensitive,
      );
      if (accepted !== true) return failure;
    }
    approvals.assertCurrent(connection);
    let signature: Uint8Array;
    if (info.imported) {
      signature = await signImportedKey(info.imported, algorithm, data);
    } else {
      const key = await loadSshKey(BROWSER_KEY_SCOPE, indexedDB, false);
      if (!equalBytes(publicBlob(await key.publicKey()), blob)) return failure;
      signature = await key.sign(data);
    }
    const latest = (await availableKeys()).find((key) => equalBytes(key.blob, blob));
    if (
      !latest ||
      latest.revision !== info.revision ||
      latest.sensitive !== info.sensitive ||
      Boolean(latest.imported) !== Boolean(info.imported)
    ) {
      return failure;
    }
    approvals.assertCurrent(connection);
    const result = new Uint8Array([...sshString(algorithm), ...sshString(signature)]);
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

async function availableKeys() {
  const [generated, imported] = await Promise.all([generatedKeyInfo(), listImportedKeys()]);
  const blob = generated && publicBlob(generated.publicKey);
  const keys = imported
    .filter((key) => !blob || !equalBytes(blob, key.blob))
    .map((key) => ({
      blob: key.blob,
      comment: key.comment,
      sensitive: key.sensitive,
      revision: key.revision,
      imported: key,
    }));
  return generated && blob
    ? [
        {
          blob,
          comment: 'WeTTY Knock',
          sensitive: generated.sensitive,
          revision: generated.revision,
          imported: undefined,
        },
        ...keys,
      ]
    : keys;
}

function identities(keys: { blob: Uint8Array; comment: string }[]): Uint8Array {
  const entries = keys.flatMap(({ blob, comment }) => [...sshString(blob), ...sshString(comment)]);
  return new Uint8Array([12, 0, 0, 0, keys.length, ...entries]);
}

async function importKey(packet: Uint8Array, signal: AbortSignal): Promise<Uint8Array> {
  const key = await prepareImportedKey(packet);
  packet.fill(0);
  const generated = await generatedKeyInfo();
  if (generated && equalBytes(key.blob, publicBlob(generated.publicKey))) return failure;
  const fingerprint = await keyFingerprint(key.blob);
  const accepted = await promptAgentAction(
    'Import SSH key?',
    `The remote host sent a private key through WeTTY. Store it in this browser for future SSH connections? Only approve if you just ran ssh-add.\n\n${key.comment || 'Unnamed key'}\n${fingerprint}`,
    'Import key',
    signal,
  );
  if (!accepted) return failure;
  await saveImportedKey(key, signal);
  return new Uint8Array([6]);
}
