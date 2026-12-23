import { createServer } from 'node:http';
import { readdir, readFile } from 'node:fs/promises';
import { extname, join, normalize, resolve, sep } from 'node:path';

const root = resolve(import.meta.dirname);
const designDir = resolve(process.env.DESIGN_DIR ?? join(root, '../../.local/design-export'));
const port = Number(process.env.PORT ?? 8766);
const cspMode = process.env.CSP_MODE ?? 'spec';
const runtime = process.env.RUNTIME ?? 'react';
const preactShim = resolve(process.env.PREACT_SHIM ?? join(root, 'preact-shim.js'));

const csp = {
  off: null,
  spec:
    "default-src 'none'; script-src 'self' 'unsafe-eval'; style-src 'self' 'unsafe-inline'; " +
    "img-src 'self' data: blob:; font-src 'self' data: blob:; media-src 'self' data: blob:; " +
    "connect-src 'none'; form-action 'none'; base-uri 'none'; frame-ancestors 'self'",
  strict:
    "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; " +
    "img-src 'self' data: blob:; font-src 'self' data: blob:; media-src 'self' data: blob:; " +
    "connect-src 'none'; form-action 'none'; base-uri 'none'; frame-ancestors 'self'",
};

const contentTypes = {
  '.html': 'text/html; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.mjs': 'text/javascript; charset=utf-8',
  '.json': 'application/json; charset=utf-8',
  '.svg': 'image/svg+xml',
  '.png': 'image/png',
  '.jpg': 'image/jpeg',
  '.jpeg': 'image/jpeg',
  '.webp': 'image/webp',
  '.woff': 'font/woff',
  '.woff2': 'font/woff2',
  '.ttf': 'font/ttf',
  '.mp3': 'audio/mpeg',
};

function send(res, status, body, headers = {}) {
  res.writeHead(status, headers);
  res.end(body);
}

async function findArtboards() {
  try {
    const canvas = JSON.parse(await readFile(join(designDir, 'canvas.json'), 'utf8'));
    if (Array.isArray(canvas.artboards) && canvas.artboards.length) {
      return canvas.artboards.map((a) => ({ file: a.file, title: a.title ?? a.file }));
    }
  } catch {}
  try {
    const names = (await readdir(designDir)).filter((n) => n.endsWith('.dc.html') || n === 'index.html').sort();
    return names.map((file) => ({ file, title: file.replace(/(\.dc)?\.html$/, '') }));
  } catch {}
  return [];
}

function previewUrl(file) {
  return '/preview/' + file.split('/').map(encodeURIComponent).join('/');
}

createServer(async (req, res) => {
  const url = new URL(req.url ?? '/', `http://${req.headers.host ?? 'localhost'}`);

  if (url.pathname === '/') {
    send(res, 200, await readFile(join(root, 'index.html')), {
      'Content-Type': contentTypes['.html'],
      'Cache-Control': 'no-store',
    });
    return;
  }

  if (url.pathname === '/artboards') {
    send(res, 200, JSON.stringify(await findArtboards()), {
      'Content-Type': contentTypes['.json'],
      'Cache-Control': 'no-store',
    });
    return;
  }

  if (url.pathname.startsWith('/preview/')) {
    const rel = normalize(decodeURIComponent(url.pathname.slice('/preview/'.length)));
    if (rel === '.' || rel === '') {
      const first = (await findArtboards())[0];
      res.writeHead(302, { Location: first ? previewUrl(first.file) : '/preview/index.html' });
      res.end();
      return;
    }
    const file = resolve(designDir, rel);
    if (file !== designDir && !file.startsWith(designDir + sep)) {
      send(res, 403, 'forbidden');
      return;
    }
    try {
      let body;
      if (runtime === 'preact' && rel === '_runtime/react.js') {
        body = await readFile(preactShim);
      } else if (runtime === 'preact' && rel === '_runtime/react-dom.js') {
        body = '';
      } else {
        body = await readFile(file);
      }
      const headers = {
        'Content-Type': contentTypes[extname(file).toLowerCase()] ?? 'application/octet-stream',
        'Cache-Control': 'no-store',
      };
      if (csp[cspMode]) headers['Content-Security-Policy'] = csp[cspMode];
      send(res, 200, body, headers);
    } catch {
      send(res, 404, 'not found');
    }
    return;
  }

  send(res, 404, 'not found');
}).listen(port, '127.0.0.1', () => {
  console.log(`design runtime spike: http://127.0.0.1:${port}/`);
  console.log(`design dir: ${designDir}`);
  console.log(`csp mode: ${cspMode}`);
  console.log(`runtime: ${runtime}`);
});
