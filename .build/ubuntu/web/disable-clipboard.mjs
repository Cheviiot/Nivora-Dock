// The container intentionally disables RDP clipboard. Avoid the upstream
// permission probe before the ready event (can block Firefox indefinitely).
import {readFileSync, writeFileSync} from 'node:fs';
const path = process.argv[2];
const source = readFileSync(path, 'utf8');
const needle = 'await a.initClipboard();';
if (source.split(needle).length !== 2) throw new Error('Unexpected IronRDP clipboard bootstrap');
writeFileSync(path, source.replace(needle, 'await Promise.resolve();'));
