// A helper on another machine, reached from a web page's worker. The page
// knows a helper by its address and its certificate's SHA-256 fingerprint.
// src/browser.rs is the WebAssembly side.

const TIMEOUT = 20_000;  // No answer for this long means the helper is gone.

/** What this browser lacks, or '' if it can use helpers. */
export function missing() {
  if (typeof WebTransport === 'undefined') return 'WebTransport';
  if (typeof WebAssembly.Suspending === 'undefined') return 'JavaScript Promise Integration';
  return '';
}

const within = (promise) => {
  let timer;
  const late = new Promise((_, no) => { timer = setTimeout(() => no(new Error('no answer')), TIMEOUT); });
  return Promise.race([promise, late]).finally(() => clearTimeout(timer));
};

class Link {
  /** `points` is the 32-byte id of the public points both sides use. */
  static async open({address, fingerprint}, points) {
    const value = Uint8Array.from(fingerprint.match(/../g), (h) => parseInt(h, 16));
    const transport = new WebTransport(`https://${address}/`, {
      serverCertificateHashes: [{algorithm: 'sha-256', value}],
    });
    transport.closed.catch(() => {});
    const link = new Link();
    link.transport = transport;
    try {
      await within(transport.ready);
      const stream = await within(transport.createBidirectionalStream());
      link.writer = stream.writable.getWriter();
      link.reader = stream.readable.getReader();
      link.writer.closed.catch(() => {});
      link.reader.closed.catch(() => {});
      link.rest = new Uint8Array(0);
      link.send(points);
      if ((await link.receive(1))[0] !== 1) throw new Error('the helper has other public points');
    } catch (error) {
      link.close();
      throw error;
    }
    return link;
  }

  /** Does not wait: a failure shows when the answer does not come. */
  send(bytes) {
    this.writer.write(bytes).catch(() => {});
  }

  async receive(len) {
    while (this.rest.length < len) {
      const {value, done} = await within(this.reader.read());
      if (done) throw new Error('the helper left');
      const all = new Uint8Array(this.rest.length + value.length);
      all.set(this.rest);
      all.set(value, this.rest.length);
      this.rest = all;
    }
    const out = this.rest.slice(0, len);
    this.rest = this.rest.slice(len);
    return out;
  }

  close() {
    try { this.transport.close(); } catch { /* already closed */ }
  }
}

/** Connections to two helpers, and the functions the WebAssembly imports. */
export class Helpers {
  constructor(memory) {
    this.links = [];
    const bytes = (at, len) => new Uint8Array(memory().buffer, at, len);
    this.imports = {
      send: (i, at, len) => this.links[i]?.send(bytes(at, len).slice()),
      receive: new WebAssembly.Suspending(async (i, at, len) => {
        try {
          const reply = await this.links[i].receive(len);
          bytes(at, len).set(reply);
          return 1;
        } catch {
          // After a failure, replies could not be matched to requests.
          this.links[i]?.close();
          this.links[i] = undefined;
          return 0;
        }
      }),
    };
  }

  async connect(helpers, points) {
    this.close();
    this.links = await Promise.all(helpers.map((h) => Link.open(h, points)));
  }

  close() {
    this.links.forEach((l) => l?.close());
    this.links = [];
  }
}
