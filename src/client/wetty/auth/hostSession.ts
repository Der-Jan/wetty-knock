import { fields } from '../../../protocol/browserAgent';
import { promptHostTrust } from './hostPrompt';
import { browserHostTrust } from './hostTrust';

/** A null reply refuses the connection. Only a successful lookup may return an empty string. */
export async function answerHostRequest(message: string, send: (reply: string) => void, signal: AbortSignal) {
  const { type, id, host, port, key } = fields(JSON.parse(message));
  if (type !== 'ssh-host' || typeof key !== 'string' || typeof id !== 'number') return;
  const lifetime = new AbortController();
  const cancel = () => {
    lifetime.abort();
  };
  signal.throwIfAborted();
  signal.addEventListener('abort', cancel, { once: true });
  const timer = setTimeout(cancel, 120000);
  let trusted: string | null = null;
  try {
    const saved = await browserHostTrust({ host, port }, key || undefined, promptHostTrust, lifetime.signal);
    lifetime.signal.throwIfAborted();
    trusted = saved ?? '';
  } catch {
    // Refusal, cancellation and unavailable storage all fail closed.
  } finally {
    clearTimeout(timer);
    signal.removeEventListener('abort', cancel);
  }
  if (!signal.aborted) send(JSON.stringify({ type, id, key: trusted }));
}
