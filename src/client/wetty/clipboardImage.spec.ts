import { expect } from 'chai';
import 'mocha';

import { uploadPath } from './clipboardImage';

describe('clipboard upload paths', () => {
  const name = 'wetty-clipboard-0123456789abcdef0123456789abcdef.png';

  it('inserts a host path without a newline', () => {
    const path = `/home/test/.cache/wetty/${name}`;
    expect(uploadPath(path)).to.equal(path);
  });

  it('quotes spaces, apostrophes and shell substitutions', () => {
    expect(uploadPath(`/tmp/Jan's $files/${name}`)).to.equal(`'/tmp/Jan'\\''s $files/${name}'`);
  });

  it('rejects control characters, traversal and arbitrary filenames', () => {
    for (const prefix of ['relative/', '/tmp/../', '/tmp/\n/', '/tmp/\x1b/']) {
      expect(uploadPath(prefix + name)).to.equal(undefined);
    }
    expect(uploadPath('/tmp/unrelated.png')).to.equal(undefined);
  });
});
