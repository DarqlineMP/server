# /// script
# requires-python = ">=3.12"
# dependencies = ["cryptography>=44"]
# ///
"""Computes the known-answer vectors of the game connection from its specification (docs/protocol/connection.md).

This is an implementation of its own: the Noise NN handshake and HChaCha20 are written here from their specifications,
and the primitives come from OpenSSL through `cryptography` and from Python's hashlib. The server and the game client
check the crate they share against its output, so a mistake both ends make alike still shows.

Run from the server directory: `uv run scripts/game_connection_vectors.py`. It rewrites
docs/fixtures/protocol/game_connection.txt.
"""

import hashlib
import hmac
import ipaddress
import struct
from pathlib import Path

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from cryptography.hazmat.primitives.asymmetric.x25519 import (
    X25519PrivateKey,
    X25519PublicKey,
)
from cryptography.hazmat.primitives.ciphers import Cipher, algorithms, modes
from cryptography.hazmat.primitives.ciphers.aead import AESGCM, ChaCha20Poly1305
from cryptography.hazmat.primitives.serialization import Encoding, PublicFormat

OUT = (
    Path(__file__).resolve().parent.parent
    / "docs"
    / "fixtures"
    / "protocol"
    / "game_connection.txt"
)

MASK_CONTEXT = b"DarqlineMP game mask\0"
PROLOGUE = b"DarqlineMP game\0"
SIGNATURE_CONTEXT = b"DarqlineMP game handshake\0"
NOISE_PROTOCOL = b"Noise_NN_25519_AESGCM_BLAKE2s"

COOKIE_REQUEST, COOKIE, INIT, RESPONSE = 1, 2, 3, 4
HELLO, PACKET, CLOSE, VOICE = 0, 1, 2, 3
SEAL_OVERHEAD = 24 + 1 + 16
MAX_PAYLOAD = 1175


def value(label: str, length: int) -> bytes:
    """Returns a fixed input that looks random and has no symmetry a byte-order mistake could hide.

    Args:
        label (str): What the value is.
        length (int): Its length in bytes.

    Returns:
        bytes: SHAKE-256 of the label.
    """
    return hashlib.shake_256(
        b"DarqlineMP game connection vectors: " + label.encode()
    ).digest(length)


# HChaCha20 (draft-irtf-cfrg-xchacha-03 section 2.2) and XChaCha20-Poly1305 on top of OpenSSL's ChaCha20-Poly1305.


def _rotl(word: int, count: int) -> int:
    return ((word << count) & 0xFFFFFFFF) | (word >> (32 - count))


def _quarter_round(s: list[int], a: int, b: int, c: int, d: int) -> None:
    s[a] = (s[a] + s[b]) & 0xFFFFFFFF
    s[d] = _rotl(s[d] ^ s[a], 16)
    s[c] = (s[c] + s[d]) & 0xFFFFFFFF
    s[b] = _rotl(s[b] ^ s[c], 12)
    s[a] = (s[a] + s[b]) & 0xFFFFFFFF
    s[d] = _rotl(s[d] ^ s[a], 8)
    s[c] = (s[c] + s[d]) & 0xFFFFFFFF
    s[b] = _rotl(s[b] ^ s[c], 7)


def hchacha20(key: bytes, nonce: bytes) -> bytes:
    """Derives the XChaCha20 subkey.

    Args:
        key (bytes): The 32-byte key.
        nonce (bytes): The first 16 bytes of the 24-byte nonce.

    Returns:
        bytes: The 32-byte subkey.
    """
    state = [0x61707865, 0x3320646E, 0x79622D32, 0x6B206574]
    state += list(struct.unpack("<8I", key)) + list(struct.unpack("<4I", nonce))
    for _ in range(10):
        _quarter_round(state, 0, 4, 8, 12)
        _quarter_round(state, 1, 5, 9, 13)
        _quarter_round(state, 2, 6, 10, 14)
        _quarter_round(state, 3, 7, 11, 15)
        _quarter_round(state, 0, 5, 10, 15)
        _quarter_round(state, 1, 6, 11, 12)
        _quarter_round(state, 2, 7, 8, 13)
        _quarter_round(state, 3, 4, 9, 14)
    return struct.pack("<8I", *(state[0:4] + state[12:16]))


def xchacha20poly1305_seal(key: bytes, nonce: bytes, plain: bytes) -> bytes:
    """Seals without associated data.

    Args:
        key (bytes): The 32-byte key.
        nonce (bytes): The 24-byte nonce.
        plain (bytes): The plaintext.

    Returns:
        bytes: The ciphertext and its tag.
    """
    return ChaCha20Poly1305(hchacha20(key, nonce[:16])).encrypt(
        b"\0" * 4 + nonce[16:], plain, None
    )


# Noise NN (the Noise Protocol Framework, revision 34, sections 5 and 7) with 25519, AESGCM and BLAKE2s.


def blake2s(data: bytes) -> bytes:
    return hashlib.blake2s(data).digest()


def hmac_blake2s(key: bytes, data: bytes) -> bytes:
    return hmac.new(key, data, hashlib.blake2s).digest()


def hkdf2(chaining_key: bytes, ikm: bytes) -> tuple[bytes, bytes]:
    temp = hmac_blake2s(chaining_key, ikm)
    first = hmac_blake2s(temp, b"\x01")
    return first, hmac_blake2s(temp, first + b"\x02")


def noise_nonce(n: int) -> bytes:
    """Encodes a Noise AESGCM nonce: 32 zero bits, then `n` big-endian.

    Args:
        n (int): The nonce.

    Returns:
        bytes: The 12-byte AEAD nonce.
    """
    return b"\0" * 4 + n.to_bytes(8, "big")


class SymmetricState:
    """The Noise symmetric state of one side of a handshake.

    Attributes:
        h (bytes): The handshake hash.
        ck (bytes): The chaining key.
        k (bytes | None): The cipher key, None before the first MixKey.
        n (int): The cipher nonce.
    """

    def __init__(self, prologue: bytes) -> None:
        self.h: bytes = (
            NOISE_PROTOCOL.ljust(32, b"\0")
            if len(NOISE_PROTOCOL) <= 32
            else blake2s(NOISE_PROTOCOL)
        )
        self.ck: bytes = self.h
        self.k: bytes | None = None
        self.n: int = 0
        self.mix_hash(prologue)

    def mix_hash(self, data: bytes) -> None:
        self.h = blake2s(self.h + data)

    def mix_key(self, ikm: bytes) -> None:
        self.ck, self.k = hkdf2(self.ck, ikm)
        self.n = 0

    def encrypt_and_hash(self, plain: bytes) -> bytes:
        if self.k is None:
            sealed = plain
        else:
            sealed = AESGCM(self.k).encrypt(noise_nonce(self.n), plain, self.h)
            self.n += 1
        self.mix_hash(sealed)
        return sealed

    def decrypt_and_hash(self, sealed: bytes) -> bytes:
        if self.k is None:
            plain = sealed
        else:
            plain = AESGCM(self.k).decrypt(noise_nonce(self.n), sealed, self.h)
            self.n += 1
        self.mix_hash(sealed)
        return plain

    def split(self) -> tuple[bytes, bytes]:
        return hkdf2(self.ck, b"")


def raw_public(key: X25519PrivateKey) -> bytes:
    return key.public_key().public_bytes(Encoding.Raw, PublicFormat.Raw)


# The game connection.


def handshake_datagram(
    mask_key: bytes, kind: int, body: bytes, length: int, nonce: bytes
) -> bytes:
    """Seals a handshake datagram: nonce, then the sealed kind, body and zero padding.

    Args:
        mask_key (bytes): The key derived from the identity key.
        kind (int): The datagram's kind.
        body (bytes): Its body.
        length (int): The datagram's length.
        nonce (bytes): The 24-byte nonce.

    Returns:
        bytes: The datagram.
    """
    assert length >= SEAL_OVERHEAD + len(body)
    plain = bytes([kind]) + body
    plain += b"\0" * (length - 24 - 16 - len(plain))
    return nonce + xchacha20poly1305_seal(mask_key, nonce, plain)


def cookie(secret: bytes, address: str) -> bytes:
    """Computes the cookie for a client address.

    Args:
        secret (bytes): The server's cookie secret.
        address (str): `ip:port`, or `[ip]:port` for IPv6.

    Returns:
        bytes: The 16-byte cookie.
    """
    host, port = address.rsplit(":", 1)
    ip = ipaddress.ip_address(host.strip("[]"))
    return hmac.new(
        secret, ip.packed + int(port).to_bytes(2, "big"), hashlib.sha256
    ).digest()[:16]


def session_datagram(
    key: bytes, mask_key: bytes, number: int, frame: int, payload: bytes
) -> tuple[bytes, bytes]:
    """Seals one datagram of an established connection.

    Args:
        key (bytes): The sender's Noise transport key.
        mask_key (bytes): The sender's packet number mask key.
        number (int): The packet number.
        frame (int): The frame byte.
        payload (bytes): The frame's payload.

    Returns:
        tuple[bytes, bytes]: The packet number mask and the datagram.
    """
    sealed = AESGCM(key).encrypt(noise_nonce(number), bytes([frame]) + payload, None)
    encryptor = Cipher(algorithms.AES(mask_key), modes.ECB()).encryptor()
    mask = (encryptor.update(sealed[:16]) + encryptor.finalize())[:8]
    masked = bytes(a ^ b for a, b in zip(number.to_bytes(8, "big"), mask, strict=True))
    return mask, masked + sealed


class Vectors:
    """The lines of the vectors file."""

    def __init__(self) -> None:
        self.lines: list[str] = []

    def comment(self, text: str) -> None:
        if self.lines:
            self.lines.append("")
        self.lines.append(f"# {text}")

    def put(self, key: str, data: bytes | int | str) -> None:
        text = data.hex() if isinstance(data, bytes) else str(data)
        self.lines.append(f"{key} = {text}".rstrip())


def main() -> None:
    # HChaCha20's test vector, draft-irtf-cfrg-xchacha-03 section 2.2.1.
    assert (
        hchacha20(
            bytes(range(32)), bytes.fromhex("000000090000004a0000000031415927")
        ).hex()
        == "82413b4227b27bfed30e42508a877d73a0f9e4d58a74a853c12ec41326d3ecdc"
    )

    v = Vectors()
    v.lines += [
        "# Known-answer vectors of the game connection (docs/protocol/connection.md), computed by",
        "# scripts/game_connection_vectors.py with an implementation of its own. Values are hex, except numbers and",
        "# addresses. The random inputs are listed in the order each side draws them.",
    ]

    seed = value("identity seed", 32)
    identity = Ed25519PrivateKey.from_private_bytes(seed)
    identity_key = identity.public_key().public_bytes(Encoding.Raw, PublicFormat.Raw)
    mask_key = blake2s(MASK_CONTEXT + identity_key)
    address = "192.0.2.7:52814"
    v.comment("The server's identity and the client's address.")
    v.put("identity_seed", seed)
    v.put("identity_key", identity_key)
    v.put("handshake_mask_key", mask_key)
    v.put("client_address", address)

    # The cookie request.
    client_nonce = value("client nonce", 16)
    request_len = 131
    request_seal_nonce = value("cookie request seal nonce", 24)
    request = handshake_datagram(
        mask_key, COOKIE_REQUEST, client_nonce, request_len, request_seal_nonce
    )
    v.comment("The cookie request: the client's nonce.")
    v.put("client_nonce", client_nonce)
    v.put("cookie_request_len", request_len)
    v.put("cookie_request_seal_nonce", request_seal_nonce)
    v.put("cookie_request", request)

    # The cookie.
    secret = value("cookie secret", 32)
    the_cookie = cookie(secret, address)
    cookie_len = 97
    cookie_seal_nonce = value("cookie seal nonce", 24)
    assert cookie_len <= request_len
    cookie_reply = handshake_datagram(
        mask_key, COOKIE, client_nonce + the_cookie, cookie_len, cookie_seal_nonce
    )
    v.comment(
        "The cookie: the request's nonce and the cookie for the client's address."
    )
    v.put("cookie_secret", secret)
    v.put("cookie_len", cookie_len)
    v.put("cookie_seal_nonce", cookie_seal_nonce)
    v.put("cookie", the_cookie)
    v.put("cookie_reply", cookie_reply)

    # The init: Noise message 1.
    client_e = X25519PrivateKey.from_private_bytes(value("client ephemeral", 32))
    prologue = PROLOGUE + identity_key
    client = SymmetricState(prologue)
    message1 = raw_public(client_e)
    client.mix_hash(message1)
    message1 += client.encrypt_and_hash(b"")
    assert len(message1) == 32
    init_len = 301
    init_seal_nonce = value("init seal nonce", 24)
    init = handshake_datagram(
        mask_key, INIT, the_cookie + message1, init_len, init_seal_nonce
    )
    v.comment("The init: the cookie and Noise message 1, the client's ephemeral key.")
    v.put("client_ephemeral", value("client ephemeral", 32))
    v.put("init_len", init_len)
    v.put("init_seal_nonce", init_seal_nonce)
    v.put("init", init)

    # The response: Noise message 2 and the signature.
    mask_keys = value("mask keys", 64)
    server_e = X25519PrivateKey.from_private_bytes(value("server ephemeral", 32))
    server = SymmetricState(prologue)
    server.mix_hash(message1[:32])
    assert server.decrypt_and_hash(message1[32:]) == b""
    message2 = raw_public(server_e)
    server.mix_hash(message2)
    server.mix_key(server_e.exchange(X25519PublicKey.from_public_bytes(message1[:32])))
    message2 += server.encrypt_and_hash(mask_keys)
    assert len(message2) == 112
    binding = server.h
    signature = identity.sign(SIGNATURE_CONTEXT + binding)
    response_len = 260
    response_seal_nonce = value("response seal nonce", 24)
    assert response_len <= init_len
    response = handshake_datagram(
        mask_key, RESPONSE, message2 + signature, response_len, response_seal_nonce
    )

    # The client's side of message 2 reaches the same state.
    client.mix_hash(message2[:32])
    client.mix_key(client_e.exchange(X25519PublicKey.from_public_bytes(message2[:32])))
    assert client.decrypt_and_hash(message2[32:]) == mask_keys
    assert client.h == binding
    up_key, down_key = server.split()
    assert client.split() == (up_key, down_key)

    v.comment(
        "The response: Noise message 2 (the server's ephemeral key, then the mask keys, the client's first) and"
    )
    v.lines.append("# the signature over the binding.")
    v.put("mask_keys", mask_keys)
    v.put("server_ephemeral", value("server ephemeral", 32))
    v.put("response_len", response_len)
    v.put("response_seal_nonce", response_seal_nonce)
    v.put("binding", binding)
    v.put("signature", signature)
    v.put("response", response)
    v.comment("The Noise transport keys: the client's sending key, then the server's.")
    v.put("client_transport_key", up_key)
    v.put("server_transport_key", down_key)

    v.comment("A cookie for an IPv6 address under the same secret.")
    address_v6 = "[2001:db8::7]:52814"
    v.put("cookie_v6_address", address_v6)
    v.put("cookie_v6", cookie(secret, address_v6))

    client_mask, server_mask = mask_keys[:32], mask_keys[32:]
    up: list[tuple[int, bytes]] = [
        (HELLO, value("client hello", 195)),
        (PACKET, b""),
        (PACKET, value("largest packet", MAX_PAYLOAD)),
        (VOICE, value("client voice", 23)),
        (CLOSE, bytes([0])),
    ]
    v.comment("Session datagrams from the client, numbered from 0.")
    for i, (frame, payload) in enumerate(up):
        mask, datagram = session_datagram(up_key, client_mask, i, frame, payload)
        v.put(f"up{i}_frame", frame)
        v.put(f"up{i}_payload", payload)
        v.put(f"up{i}_mask", mask)
        v.put(f"up{i}_datagram", datagram)
    down: list[tuple[int, bytes]] = [
        (HELLO, value("server hello", 59)),
        (PACKET, value("server packet", 30)),
    ]
    v.comment("Session datagrams from the server, numbered from 0.")
    for i, (frame, payload) in enumerate(down):
        mask, datagram = session_datagram(down_key, server_mask, i, frame, payload)
        v.put(f"down{i}_frame", frame)
        v.put(f"down{i}_payload", payload)
        v.put(f"down{i}_mask", mask)
        v.put(f"down{i}_datagram", datagram)
    far = [5000, 2**20 + 7, 2**28 - 2**16 - 1, 2**28 - 1]
    v.comment(
        "Session datagrams from the server after those, with numbers far apart; 2^28 - 1 is the last a key seals."
    )
    for i, number in enumerate(far):
        payload = value(f"far packet {i}", 12)
        mask, datagram = session_datagram(
            down_key, server_mask, number, PACKET, payload
        )
        v.put(f"far{i}_number", number)
        v.put(f"far{i}_frame", PACKET)
        v.put(f"far{i}_payload", payload)
        v.put(f"far{i}_mask", mask)
        v.put(f"far{i}_datagram", datagram)

    _ = OUT.write_bytes(("\n".join(v.lines) + "\n").encode())


if __name__ == "__main__":
    main()
