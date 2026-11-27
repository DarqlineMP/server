// A minimal auth site for DarqlineMP web login, for trying the flow on one computer. Node 20+, no dependencies.
//
// The game server's auth resource shows a login form; the form posts {username, password, ticket} here; this site
// checks the password and answers a JWT (EdDSA) that names the user for that game server and ticket. The game server
// checks the JWT with this site's public key and tells the auth resource who signed in.
//
//   node server.mjs --audience <the game server's key, hex> [--port 8090] [--id example]
//
// Users are kept in memory: the first login of a name registers it with its password. A real site keeps users in a
// database, hashes with a stronger KDF and serves HTTPS; only http on 127.0.0.1 is accepted by DarqlineMP for testing.

import { createServer } from "node:http";
import {
  createPrivateKey,
  createPublicKey,
  generateKeyPairSync,
  randomBytes,
  scryptSync,
  sign,
  timingSafeEqual,
} from "node:crypto";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const args = Object.fromEntries(
  process.argv.slice(2).flatMap((arg, i, all) => (arg.startsWith("--") ? [[arg.slice(2), all[i + 1]]] : [])),
);
const PORT = Number(args.port ?? 8090);
const ID = args.id ?? "example";
const AUDIENCE = args.audience;
if (!AUDIENCE || !/^[0-9a-f]{64}$/.test(AUDIENCE)) {
  console.error("--audience must be the game server's key: the 64 hex digits its log prints at start");
  process.exit(2);
}
// How long a JWT is good for: enough to reach the game server, far below its 10-minute limit.
const LIFETIME_SECONDS = 120;

// The signing key stays across restarts, so the public key in server.toml stays right.
const KEY_FILE = fileURLToPath(new URL("./provider-key.pem", import.meta.url));
if (!existsSync(KEY_FILE)) {
  const { privateKey } = generateKeyPairSync("ed25519");
  writeFileSync(KEY_FILE, privateKey.export({ type: "pkcs8", format: "pem" }), { mode: 0o600 });
}
const privateKey = createPrivateKey(readFileSync(KEY_FILE));
const publicKey = createPublicKey(privateKey).export({ format: "jwk" }).x;

const users = new Map(); // name -> {salt, hash}

const base64url = (bytes) => Buffer.from(bytes).toString("base64url");

function jwt(subject, ticket) {
  const now = Math.floor(Date.now() / 1000);
  const header = base64url(JSON.stringify({ alg: "EdDSA", typ: "JWT" }));
  const claims = base64url(
    JSON.stringify({ iss: ID, aud: AUDIENCE, sub: subject, nonce: ticket, iat: now, exp: now + LIFETIME_SECONDS }),
  );
  const signed = `${header}.${claims}`;
  return `${signed}.${base64url(sign(null, Buffer.from(signed), privateKey))}`;
}

// A name and password check; the first login of a name registers it.
function login(name, password) {
  const user = users.get(name);
  if (!user) {
    const salt = randomBytes(16);
    users.set(name, { salt, hash: scryptSync(password, salt, 32) });
    return "registered";
  }
  return timingSafeEqual(scryptSync(password, user.salt, 32), user.hash) ? "signed in" : null;
}

// Only a DarqlineMP view page may call: its origin is https://<resource>.dlmp.invalid.
function cors(req, res) {
  const origin = req.headers.origin ?? "";
  if (!/^https:\/\/[a-z0-9_-]+\.dlmp\.invalid$/.test(origin)) return false;
  res.setHeader("Access-Control-Allow-Origin", origin);
  res.setHeader("Access-Control-Allow-Methods", "POST");
  res.setHeader("Access-Control-Allow-Headers", "Content-Type");
  // The page is not on this computer's network as far as the browser knows; the login form may still call it.
  res.setHeader("Access-Control-Allow-Private-Network", "true");
  res.setHeader("Vary", "Origin");
  return true;
}

function answer(res, status, body) {
  res.writeHead(status, { "Content-Type": "application/json" });
  res.end(JSON.stringify(body));
}

createServer((req, res) => {
  if (!cors(req, res)) return answer(res, 403, { error: "not a DarqlineMP page" });
  if (req.method === "OPTIONS") return res.writeHead(204).end();
  if (req.method !== "POST" || req.url !== "/login") return answer(res, 404, { error: "not found" });
  let body = "";
  req.on("data", (chunk) => {
    body += chunk;
    if (body.length > 4096) req.destroy();
  });
  req.on("end", () => {
    let form;
    try {
      form = JSON.parse(body);
    } catch {
      return answer(res, 400, { error: "not JSON" });
    }
    const { username, password, ticket } = form ?? {};
    const name = String(username ?? "")
      .trim()
      .toLowerCase();
    if (
      !/^[a-z0-9_.-]{3,32}$/.test(name) ||
      String(password ?? "").length < 4 ||
      !/^[A-Za-z0-9_-]{43}$/.test(ticket ?? "")
    ) {
      return answer(res, 400, { error: "name of 3..32 letters, digits, _ . -; password of 4 or more; a ticket" });
    }
    const outcome = login(name, String(password));
    if (!outcome) return answer(res, 401, { error: "wrong password" });
    console.log(`${name}: ${outcome}`);
    answer(res, 200, { token: jwt(`user:${name}`, ticket), message: outcome });
  });
}).listen(PORT, "127.0.0.1", () => {
  console.log(`auth site '${ID}' on http://127.0.0.1:${PORT} for the game server ${AUDIENCE.slice(0, 16)}...`);
  console.log("server.toml:");
  console.log(`[[auth.providers]]\nid = "${ID}"\norigin = "http://127.0.0.1:${PORT}"\npublic_key = "${publicKey}"`);
});
