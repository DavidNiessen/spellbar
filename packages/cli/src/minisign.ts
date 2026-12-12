/**
 * Minisign keys and signatures (Ed25519, pre-hashed with BLAKE2b-512), the format the app
 * verifies for the official marketplace's catalogue and build attestations. Files are
 * compatible with `minisign` itself: `minisign -G -W` keys work here, and `minisign -V`
 * checks what this module signs.
 *
 * Secret keys are read and written unencrypted (minisign's `-W`): the marketplace's key
 * lives in the CI's secret store, which protects it.
 */

import {
  createHash,
  createPrivateKey,
  createPublicKey,
  generateKeyPairSync,
  randomBytes,
  sign,
  verify,
} from "node:crypto";
import { blake2b } from "./blake2b";

const SIGNATURE_ALGORITHM = Buffer.from("Ed");
const PREHASHED = Buffer.from("ED");
const CHECKSUM_ALGORITHM = Buffer.from("B2");

/** A minisign key pair. */
export interface SecretKey {
  /** Eight bytes naming the key in signatures. */
  id: Buffer;
  /** The Ed25519 seed. */
  seed: Buffer;
  /** The Ed25519 public key. */
  publicKey: Buffer;
}

const base64url = (bytes: Buffer): string => bytes.toString("base64url");

/** Makes a new key. */
export function generateKey(): SecretKey {
  const { privateKey, publicKey } = generateKeyPairSync("ed25519");
  const jwk = privateKey.export({ format: "jwk" });
  const pub = publicKey.export({ format: "jwk" });
  return {
    id: randomBytes(8),
    seed: Buffer.from(jwk.d as string, "base64url"),
    publicKey: Buffer.from(pub.x as string, "base64url"),
  };
}

/** The key ID as minisign prints it. */
export function keyIdText(id: Buffer): string {
  return Buffer.from(id).reverse().toString("hex").toUpperCase();
}

/** The `.pub` file of a key. */
export function publicKeyFile(key: SecretKey): string {
  const body = Buffer.concat([SIGNATURE_ALGORITHM, key.id, key.publicKey]);
  return `untrusted comment: minisign public key ${keyIdText(key.id)}\n${body.toString("base64")}\n`;
}

/** The secret key file of a key, unencrypted. */
export function secretKeyFile(key: SecretKey): string {
  const secret = Buffer.concat([key.seed, key.publicKey]);
  const checksum = blake2b(Buffer.concat([SIGNATURE_ALGORITHM, key.id, secret]), 32);
  const body = Buffer.concat([
    SIGNATURE_ALGORITHM,
    Buffer.alloc(2), // no key derivation: not encrypted
    CHECKSUM_ALGORITHM,
    Buffer.alloc(32), // salt
    Buffer.alloc(8), // opslimit
    Buffer.alloc(8), // memlimit
    key.id,
    secret,
    checksum,
  ]);
  return `untrusted comment: minisign encrypted secret key\n${body.toString("base64")}\n`;
}

/** The second line of a minisign file (the first is a comment), or the text itself. */
function payload(text: string): Buffer {
  const lines = text.trim().split(/\r?\n/);
  const line = lines.length > 1 ? lines[1] : lines[0];
  return Buffer.from((line ?? "").trim(), "base64");
}

/** Reads an unencrypted minisign secret key file. */
export function readSecretKey(text: string): SecretKey {
  const bytes = payload(text);
  if (bytes.length !== 158 || !bytes.subarray(0, 2).equals(SIGNATURE_ALGORITHM)) {
    throw new Error("not a minisign secret key");
  }
  if (!bytes.subarray(2, 4).equals(Buffer.alloc(2))) {
    throw new Error(
      "the secret key is encrypted; make an unencrypted one (minisign -G -W) for the CI's secret store",
    );
  }
  const id = bytes.subarray(54, 62);
  const secret = bytes.subarray(62, 126);
  const checksum = bytes.subarray(126, 158);
  const expected = blake2b(Buffer.concat([SIGNATURE_ALGORITHM, id, secret]), 32);
  if (!checksum.equals(expected)) throw new Error("the secret key's checksum does not match");
  return {
    id: Buffer.from(id),
    seed: Buffer.from(secret.subarray(0, 32)),
    publicKey: Buffer.from(secret.subarray(32)),
  };
}

function privateKeyObject(key: SecretKey) {
  return createPrivateKey({
    key: { kty: "OKP", crv: "Ed25519", d: base64url(key.seed), x: base64url(key.publicKey) },
    format: "jwk",
  });
}

/**
 * A `.minisig` file for `data`, with `trustedComment` (one line) signed along: what the
 * app reads as the signed statement.
 */
export function signData(key: SecretKey, data: Uint8Array, trustedComment: string): string {
  if (/[\r\n]/.test(trustedComment)) throw new Error("the trusted comment must be one line");
  const privateKey = privateKeyObject(key);
  const digest = createHash("blake2b512").update(data).digest();
  const signature = sign(null, digest, privateKey);
  const global = sign(null, Buffer.concat([signature, Buffer.from(trustedComment)]), privateKey);
  const first = Buffer.concat([PREHASHED, key.id, signature]).toString("base64");
  return [
    `untrusted comment: signature from ${keyIdText(key.id)}`,
    first,
    `trusted comment: ${trustedComment}`,
    global.toString("base64"),
    "",
  ].join("\n");
}

/** Checks a `.minisig` file against a public key (`.pub` text or its base64 line); returns
 * the trusted comment. */
export function verifyData(publicKeyText: string, data: Uint8Array, signatureText: string): string {
  const pub = payload(publicKeyText);
  if (pub.length !== 42 || !pub.subarray(0, 2).equals(SIGNATURE_ALGORITHM)) {
    throw new Error("not a minisign public key");
  }
  const lines = signatureText.trim().split(/\r?\n/);
  const first = Buffer.from(lines[1] ?? "", "base64");
  const comment = (lines[2] ?? "").replace(/^trusted comment: /, "");
  const global = Buffer.from(lines[3] ?? "", "base64");
  if (first.length !== 74 || !first.subarray(0, 2).equals(PREHASHED)) {
    throw new Error("not a pre-hashed minisign signature");
  }
  if (!first.subarray(2, 10).equals(pub.subarray(2, 10))) {
    throw new Error("signed by another key");
  }
  const publicKey = createPublicKey({
    key: { kty: "OKP", crv: "Ed25519", x: base64url(pub.subarray(10)) },
    format: "jwk",
  });
  const signature = first.subarray(10);
  const digest = createHash("blake2b512").update(data).digest();
  if (!verify(null, digest, publicKey, signature)) throw new Error("the signature does not match");
  if (!verify(null, Buffer.concat([signature, Buffer.from(comment)]), publicKey, global)) {
    throw new Error("the trusted comment does not match");
  }
  return comment;
}
