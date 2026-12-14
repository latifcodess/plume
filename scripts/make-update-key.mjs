// Paire de clés ed25519 pour signer les mises à jour de Plume (format minisign).
// Usage, une seule fois : node scripts/make-update-key.mjs <fichier-de-la-clé-privée>
// - clé privée : écrite dans ce fichier (PKCS#8 PEM, droits 600), à mettre dans le secret
//   GitHub PLUME_SIGNING_KEY et à sauvegarder hors du dépôt ; jamais dans le dépôt ;
// - clé publique : écrite dans assets/update-key.pub (format minisign), intégrée au binaire.
import { generateKeyPairSync, randomBytes } from 'node:crypto';
import { existsSync, writeFileSync } from 'node:fs';

const out = process.argv[2];
if (!out) throw new Error('usage : node scripts/make-update-key.mjs <fichier-de-la-clé-privée>');
if (existsSync(out)) throw new Error(`${out} existe déjà : rien n'est écrasé`);
const { publicKey, privateKey } = generateKeyPairSync('ed25519');
const keyId = randomBytes(8);
// Clé publique brute : les 32 derniers octets du SPKI DER d'une clé ed25519.
const raw = publicKey.export({ format: 'der', type: 'spki' }).subarray(-32);
const id = Buffer.from(keyId).reverse().toString('hex').toUpperCase();
const pub = Buffer.concat([Buffer.from('Ed'), keyId, raw]).toString('base64');
writeFileSync(out, privateKey.export({ format: 'pem', type: 'pkcs8' }), { mode: 0o600 });
writeFileSync('assets/update-key.pub', `untrusted comment: clé publique des mises à jour de Plume (minisign ${id})\n${pub}\n`);
console.log(`clé ${id} : privée dans ${out}, publique dans assets/update-key.pub`);
