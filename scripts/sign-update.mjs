// Signe des fichiers de release au format minisign (ed25519, empreinte BLAKE2b-512 : « ED »).
// Usage (CI) : PLUME_SIGNING_KEY="<PEM>" node scripts/sign-update.mjs <version> <fichier>…
// Écrit <fichier>.minisig à côté de chaque fichier. Le commentaire de confiance (signé lui
// aussi) vaut « plume <version> <nom du fichier> » : Plume le vérifie, une signature ne peut
// donc pas resservir pour un autre fichier ou une autre version. Vérifiable avec minisign :
// minisign -Vm <fichier> -p assets/update-key.pub
import { createHash, createPrivateKey, createPublicKey, sign, verify } from 'node:crypto';
import { readFileSync, writeFileSync } from 'node:fs';
import { basename } from 'node:path';

const [version, ...files] = process.argv.slice(2);
if (!/^\d+\.\d+\.\d+$/.test(version ?? '') || files.length === 0) throw new Error('usage : sign-update.mjs <x.y.z> <fichier>…');
const pem = process.env.PLUME_SIGNING_KEY;
if (!pem) throw new Error('PLUME_SIGNING_KEY absent');
const key = createPrivateKey(pem);

// Clé publique du dépôt : identifiant de clé, et contrôle que la clé privée lui correspond.
const pubLine = readFileSync(new URL('../assets/update-key.pub', import.meta.url), 'utf8').trim().split('\n').pop();
const pub = Buffer.from(pubLine, 'base64');
if (pub.length !== 42 || pub.subarray(0, 2).toString() !== 'Ed') throw new Error('assets/update-key.pub illisible');
const keyId = pub.subarray(2, 10);
const derived = createPublicKey(key).export({ format: 'der', type: 'spki' }).subarray(-32);
if (!derived.equals(pub.subarray(10))) throw new Error('la clé privée ne correspond pas à assets/update-key.pub');

for (const file of files) {
  const hash = createHash('blake2b512').update(readFileSync(file)).digest();
  const sig = sign(null, hash, key);
  const trusted = `plume ${version} ${basename(file)}`;
  const global = sign(null, Buffer.concat([sig, Buffer.from(trusted)]), key);
  if (!verify(null, hash, createPublicKey(key), sig)) throw new Error(`signature invalide : ${file}`);
  const line = Buffer.concat([Buffer.from('ED'), keyId, sig]).toString('base64');
  writeFileSync(`${file}.minisig`, `untrusted comment: signature de Plume (minisign)\n${line}\ntrusted comment: ${trusted}\n${global.toString('base64')}\n`);
  console.log(`signé : ${file}`);
}
