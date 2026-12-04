import fs from 'node:fs';
import path from 'node:path';
import zlib from 'node:zlib';
import { fileURLToPath } from 'node:url';
import esbuild from '../../node_modules/esbuild/lib/main.js';
import { CANVAS_HTML } from '../../packages/@solo-website-system/canvas-bridge/src/host.mjs';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(__dirname, '../..');
const distDir = path.join(__dirname, 'dist');
const checkMode = process.argv.includes('--check');

const MAX_BUILDER_GZIP_BYTES = 60 * 1024;

const result = await esbuild.build({
  entryPoints: [path.join(__dirname, 'src/main.mjs')],
  bundle: true,
  minify: true,
  format: 'esm',
  platform: 'browser',
  target: ['es2022'],
  write: false,
  outfile: path.join(distDir, 'builder.js'),
  nodePaths: [path.join(repoRoot, 'node_modules')],
});

const jsOut = result.outputFiles[0].contents;
const jsGzip = zlib.gzipSync(jsOut, { level: 9 }).byteLength;
if (jsGzip >= MAX_BUILDER_GZIP_BYTES) {
  console.error(`FAIL: builder.js gzipped is ${jsGzip} B (budget < ${MAX_BUILDER_GZIP_BYTES} B)`);
  process.exit(1);
}

const inspectorCss = fs.readFileSync(
  path.join(repoRoot, 'packages/@solo-website-system/inspector-kit/src/inspector.css'),
);
const builderCss = fs.readFileSync(path.join(__dirname, 'src/builder.css'));
const cssOut = Buffer.concat([inspectorCss, Buffer.from('\n'), builderCss]);
const indexHtml = fs.readFileSync(path.join(__dirname, 'index.html'));
const canvasBridgeJs = fs.readFileSync(
  path.join(repoRoot, 'packages/@solo-website-system/canvas-bridge/dist/canvas-bridge.js'),
);
const canvasHtml = Buffer.from(CANVAS_HTML, 'utf8');

const expectedFiles = new Map([
  ['builder.js', Buffer.from(jsOut)],
  ['builder.css', cssOut],
  ['index.html', indexHtml],
  ['canvas-bridge.js', canvasBridgeJs],
  ['canvas.html', canvasHtml],
]);

if (checkMode) {
  let stale = false;
  for (const [name, expected] of expectedFiles.entries()) {
    const filePath = path.join(distDir, name);
    if (!fs.existsSync(filePath)) {
      console.error(`FAIL: missing built builder artifact: apps/builder/dist/${name}`);
      stale = true;
      continue;
    }
    const actual = fs.readFileSync(filePath);
    if (!actual.equals(expected)) {
      console.error(`FAIL: stale builder artifact: apps/builder/dist/${name}`);
      stale = true;
    }
  }
  if (stale) {
    console.error('Run `npm run build:builder` to regenerate apps/builder/dist.');
    process.exit(1);
  }
  console.log(`check:builder OK (builder.js ${jsOut.byteLength} B raw / ${jsGzip} B gzip)`);
} else {
  fs.mkdirSync(distDir, { recursive: true });
  for (const [name, content] of expectedFiles.entries()) {
    fs.writeFileSync(path.join(distDir, name), content);
  }
  console.log(`build:builder wrote ${expectedFiles.size} files (builder.js ${jsOut.byteLength} B raw / ${jsGzip} B gzip)`);
}
