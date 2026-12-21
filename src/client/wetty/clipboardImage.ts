import Toastify from 'toastify-js';

const MAX_IMAGE_BYTES = 5 * 1024 * 1024;
// A multiple of three bytes, keeping each base64 frame below the WebSocket limit.
const CHUNK_BYTES = 384 * 1024;

function notify(text: string): void {
  Toastify({ text, duration: 8000, gravity: 'bottom', position: 'right', stopOnFocus: true }).showToast();
}

/** Only insert generated image names. Quote paths containing shell metacharacters. */
export function uploadPath(path: string): string | undefined {
  if (!path.startsWith('/') || !/\/wetty-clipboard-[a-f0-9]{32}\.(png|jpg)$/.test(path)) return undefined;
  if (/\p{Cc}/u.test(path) || path.split('/').includes('..')) return undefined;
  if (/^[A-Za-z0-9_./-]+$/.test(path)) return path;
  return `'${path.replace(/'/g, "'\\''")}'`;
}

/** Install only when the server explicitly advertises image uploads. */
export function clipboardProbe(send: (message: string) => void, signal: AbortSignal): (message: string) => void {
  let busy = false;

  function paste(event: ClipboardEvent): void {
    const file = Array.from(event.clipboardData?.files ?? []).find((item) => item.type.startsWith('image/'));
    if (!file) return;
    event.preventDefault();
    event.stopImmediatePropagation();
    if (busy) {
      notify('Another image is still uploading.');
      return;
    }
    if (!['image/png', 'image/jpeg'].includes(file.type) || !file.size || file.size > MAX_IMAGE_BYTES) {
      notify('Paste a PNG or JPEG up to 5 MiB.');
      return;
    }
    busy = true;
    const reader = new FileReader();
    reader.onerror = () => {
      busy = false;
      notify('Could not read the clipboard image.');
    };
    reader.onload = () => {
      if (signal.aborted || typeof reader.result !== 'string') return;
      const encoded = reader.result.split(',')[1];
      for (let offset = 0; offset < file.size; offset += CHUNK_BYTES) {
        const data = encoded.slice((offset / 3) * 4, ((offset + CHUNK_BYTES) / 3) * 4);
        send(JSON.stringify({ type: 'clipboard-image', offset, total: file.size, data }));
      }
    };
    reader.readAsDataURL(file);
  }

  return (message) => {
    let reply: { type: string; path?: string; size?: number };
    try {
      reply = JSON.parse(message) as typeof reply;
    } catch {
      return;
    }
    if (reply.type === 'clipboard-ready') {
      document.getElementById('terminal')?.addEventListener('paste', paste, { capture: true, signal });
      return;
    }
    if (!busy || signal.aborted) return;
    if (reply.type === 'clipboard-saved' && typeof reply.path === 'string' && typeof reply.size === 'number') {
      busy = false;
      notify(`Saved in WeTTY container only (${String(reply.size)} bytes): ${reply.path}`);
    } else if (reply.type === 'clipboard-uploaded' && typeof reply.path === 'string') {
      busy = false;
      const path = uploadPath(reply.path);
      if (path !== undefined) window.wetty_term?.paste?.(path);
    } else if (reply.type === 'clipboard-full') {
      busy = false;
      notify('Image limit reached for this session (100 images or 50 MiB).');
    } else if (reply.type === 'clipboard-error') {
      busy = false;
      notify('Could not save the clipboard image in the WeTTY container.');
    }
  };
}
