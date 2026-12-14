/** Feature-owned markup: keep the upstream page template unchanged. */
export function createSshKeyControl(): HTMLButtonElement {
  const existing = document.querySelector<HTMLButtonElement>('#ssh-key-create');
  if (existing) return existing;

  const root = document.createElement('div');
  root.id = 'ssh-key-tools';
  const button = document.createElement('button');
  button.id = 'ssh-key-create';
  button.type = 'button';
  button.title = 'Manage SSH keys';
  button.setAttribute('aria-label', button.title);
  const icon = document.createElement('i');
  icon.className = 'fas fa-key';
  icon.setAttribute('aria-hidden', 'true');
  button.append(icon);
  root.append(button);
  document.body.append(root);
  return button;
}
