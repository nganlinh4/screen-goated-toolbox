/** Runs every `*.spec.ts` here, translated by the same tool that builds the page. */
import { readdirSync } from 'node:fs';
import { createServer } from 'vite';

const server = await createServer({ server: { middlewareMode: true, hmr: false, ws: false }, appType: 'custom', logLevel: 'error' });
try {
  for (const file of readdirSync(import.meta.dirname).filter(name => name.endsWith('.spec.ts'))) await server.ssrLoadModule(`/tests/${file}`);
} finally {
  await server.close();
}
