import { readFileSync } from 'node:fs';

const read = (file) => readFileSync(new URL(`../../../${file}`, import.meta.url), 'utf8');

// The version the site offers: the new client's once it has been released
// (`cargo xtask version` takes the `-dev` away), 0.1's until then.
export const version = released(
  read('next/app/drifting/Cargo.toml').match(/^version = "(.+)"$/m)[1],
  JSON.parse(read('package.json')).version,
);

export function released(next, old) {
  if (!next.endsWith('-dev')) return next;
  if (next === '0.2.0-dev') return old;
  throw new Error(`next/ is at ${next}: build the site from the released version`);
}
