#!/usr/bin/env python3
# A partial, independent check of vectors/WFSS_VECTORS.txt: the values that
# need only SHA-256 and HMAC-SHA256 are computed again here from the formulas
# of the specification (sections 3.2, 4.1, 4.2, 6.3, 6.5, 8.3 to
# 8.5, 8.8, 13.3, 18.1, 23.3, 27.3, 27.5, 31.2, 33.9) and from the inputs of
# the file. It is not the second program of section 41, which reproduces
# every vector (X25519, ML-KEM, ChaCha20-Poly1305, Noise) in a separate
# session from the specification only; it catches early a formula of the
# text that the reference implementation does not follow.
#
# With the specification as a second argument it also checks that
# the SHA-256 of the file that section 41 names is that of this file.
#
# Standard library only. Usage:
#   python3 -I tools/vectors_check.py [vectors/WFSS_VECTORS.txt [WFSS_PROTOCOL.md]]
#
# SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

import hashlib
import hmac
import os
import re
import sys


def load(path):
    vals = {}
    section = None
    key = None
    with open(path, "r", encoding="ascii") as f:
        for raw in f:
            line = raw.rstrip("\n")
            if line.startswith("#") or not line.strip():
                key = None
                continue
            if line.startswith("["):
                section = line.strip("[]")
                continue
            if line.startswith("    "):
                if key is None:
                    raise ValueError("a continuation without a name: " + line)
                vals[key] += line.strip()
                continue
            name, _, value = line.partition(" =")
            key = section + "." + name
            if key in vals:
                raise ValueError("twice: " + key)
            vals[key] = value.strip()
    return vals


class Check:
    def __init__(self, vals):
        self.v = vals
        self.count = 0
        self.failed = []

    def b(self, key):
        return bytes.fromhex(self.v[key])

    def n(self, key):
        return int(self.v[key])

    def s(self, key):
        x = self.v[key]
        if not (x.startswith('"') and x.endswith('"')):
            raise ValueError("not a text: " + key)
        return x[1:-1]

    def eq(self, what, got, want):
        self.count += 1
        if got != want:
            self.failed.append(what)


def mac(k, *parts):
    return hmac.new(k, b"".join(parts), hashlib.sha256).digest()


def kdf3(k, label, ctx=b""):
    # HKDF-Expand with L = 32: one block, HMAC(PRK, info || 01).
    return mac(k, b"WFAS3 " + label + ctx, b"\x01")


def u64(n):
    return n.to_bytes(8, "big")


def stream(label):
    seed = hashlib.sha256(label).digest()
    i = 0
    while True:
        yield from hashlib.sha256(seed + u64(i)).digest()
        i += 1


def take(gen, n):
    return bytes(next(gen) for _ in range(n))


def main():
    here = os.path.dirname(os.path.abspath(__file__))
    path = sys.argv[1] if len(sys.argv) > 1 else os.path.join(here, "..", "vectors", "WFSS_VECTORS.txt")
    c = Check(load(path))
    v = c.b

    # Section 4.1 and 4.2.
    k_fix = v("pair.k_fix")
    s_i = v("pair.a_static_public")
    s_r = v("pair.b_static_public")
    for name, label in [
        ("k_tag_hello", b"wfss1 tag hello"),
        ("k_tag_init", b"wfss1 tag i"),
        ("k_hint", b"wfss1 hint"),
        ("k_hctr", b"wfss1 hctr"),
        ("k_mac_r", b"wfss1 mac r"),
    ]:
        c.eq(name, kdf3(k_fix, label), v("pair." + name))
    c.eq("psk0 a", kdf3(k_fix, b"wfss1 psk", s_i + s_r), v("pair.psk0_a_opens"))
    c.eq("psk0 b", kdf3(k_fix, b"wfss1 psk", s_r + s_i), v("pair.psk0_b_opens"))
    c.eq("mac1 to b", kdf3(v("pair.b_entry_key"), b"wfss1 mac1"), v("pair.k_mac1_to_b"))
    c.eq("mac1 to a", kdf3(v("pair.a_entry_key"), b"wfss1 mac1"), v("pair.k_mac1_to_a"))

    # Section 6.5: the pair code.
    low, high = sorted([s_i, s_r])
    h = hashlib.sha256(b"wfss1 pair code" + low + high).digest()[:4].hex().upper()
    c.eq("pair code", h[:4] + "-" + h[4:], c.s("pair.pair_code"))

    # Section 13.3: hints.
    k_hint = v("pair.k_hint")
    for name, n in [("hint_1", 1), ("hint_2", 2), ("hint_2_pow_62", 1 << 62)]:
        c.eq(name, mac(k_hint, s_i, s_r, u64(n))[:16], v("hints." + name))

    # Section 8.3: the Hellos.
    r = stream(b"vector R")
    c.eq("hello random draw", take(r, 8), v("hello.hello_random"))
    k_mac1 = v("pair.k_mac1_to_b")
    for prefix, rnd in [("hello", v("hello.hello_random")), ("hello2", bytes([9] * 8))]:
        hello = v("hello." + prefix)
        n = c.n("hello." + prefix + "_counter")
        hint = mac(k_hint, s_i, s_r, u64(n))[:16]
        mask = mac(v("pair.k_hctr"), s_i, s_r, hint, rnd)[:8]
        masked = bytes(a ^ b for a, b in zip(u64(n), mask))
        head = b"\xa5\x01\x00\x00" + hint + masked + rnd
        tag = mac(v("pair.k_tag_hello"), head, s_i, s_r)[:16]
        mac1 = mac(k_mac1, head + tag)[:16]
        c.eq(prefix, head + tag + mac1, hello)

    # Sections 8.4, 8.5, 8.8: challenge, prologue, Refuse.
    t = stream(b"vector T")
    challenge = take(t, 32)
    c.eq("challenge draw", challenge, v("handshake.t_draw_challenge"))
    c.eq("challenge message", b"\xa5\x02\x00\x00" + challenge, v("handshake.challenge_message"))
    hello = v("hello.hello")
    prologue = b"WFSS\x01" + hello[4:36] + challenge
    c.eq("prologue", prologue, v("handshake.prologue"))
    init = v("handshake.init")
    c.eq("init length", len(init), 1364)
    c.eq("init header", init[:4], b"\xa5\x10\x00\x00")
    c.eq("resp header", v("handshake.resp")[:4], b"\xa5\x11\x00\x00")
    refuse_head = b"\xa5\x12\x00\x00\x01" + bytes(11)
    refuse_mac = mac(v("pair.k_mac_r"), prologue, init, s_i, s_r, refuse_head)[:16]
    c.eq("refuse", refuse_head + refuse_mac, v("handshake.refuse"))
    # The draws of R after the Hello random, and those of T after the
    # challenge, in their order.
    c.eq("r request", take(r, 16), v("handshake.r_draw_request"))
    c.eq("r e", take(r, 32), v("handshake.r_draw_e"))
    c.eq("r mlkem", take(r, 64), v("handshake.r_draw_mlkem_keygen"))
    c.eq("t e", take(t, 32), v("handshake.t_draw_e"))
    c.eq("t mlkem", take(t, 32), v("handshake.t_draw_mlkem_encaps"))
    c.eq("init request", init[4:20], v("handshake.r_draw_request"))

    # Section 31.2: request codes; section 33.9: the cost of a text.
    k_code = v("handshake.session_code")
    for epoch in [1, 2, 0xFFFF]:
        code = int.from_bytes(mac(k_code, epoch.to_bytes(2, "big"))[:4], "big") % 1000
        c.eq("request code %d" % epoch, code, c.n("commands.request_code_epoch_%d" % epoch))
    c.eq("text cost", max(1, -(-len(v("text.text_out")) // 4)), c.n("text.text_cost"))

    # Section 18.1 and 19.1: the records are 256 bytes; the clear part of
    # T starts with PING (type 0x34, 4 bytes).
    c.eq("t2r record length", len(v("records.t2r_record")), 256)
    c.eq("t2r plain ping", v("records.t2r_plain")[:6], bytes.fromhex("3404a1b2c3d4"))
    c.eq("r2t plain pong", v("records.r2t_plain")[:6], bytes.fromhex("3504a1b2c3d4"))

    # Section 23.3: the unicast headers.
    c.eq("video header", v("unicast.video")[:16], b"\xa5\x20\x00\x00" + (0x01020304).to_bytes(4, "big") + u64(0))
    c.eq("audio header", v("unicast.audio")[:16], b"\xa5\x20\x00\x00" + (0x01020304).to_bytes(4, "big") + u64(1))
    c.eq("report header", v("unicast.report")[:16], b"\xa5\x20\x00\x00" + (77).to_bytes(4, "big") + u64(0))
    c.eq("video length", len(v("unicast.video")), 576)
    c.eq("audio length", len(v("unicast.audio")), 376)
    c.eq("report length", len(v("unicast.report")), 256)

    # Sections 27.3 and 27.5: GROUP and the datagram of the group.
    g = stream(b"vector group")
    gk = take(g, 32)
    tk = take(g, 32)
    c.eq("group key draw", gk, v("group.group_key"))
    c.eq("tag key draw", tk, v("group.tag_key"))
    frame = (0x1A2B3C4D).to_bytes(4, "big") + (1).to_bytes(4, "big") + u64(0) + gk + tk
    frame += bytes([5, 4]) + bytes(12) + bytes([239, 255, 10, 20]) + (576).to_bytes(2, "big")
    c.eq("group frame", frame, v("group.group_frame"))
    dg = v("group.group_video")
    c.eq("group datagram length", len(dg), 576)
    head = b"\xa5\x30\x00\x00" + (0x1A2B3C4D).to_bytes(4, "big") + (1).to_bytes(4, "big") + u64(0)
    c.eq("group header", dg[:20], head)
    signed = dg[:576 - 128]
    tags = dg[576 - 128:]
    for slot in range(16):
        tag = tags[slot * 8:slot * 8 + 8]
        if slot == 5:
            c.eq("slot 5 tag", tag, mac(tk, signed)[:8])
        else:
            c.eq("slot %d draw" % slot, tag, take(g, 8))
            c.eq("slot %d listed" % slot, tag, v("group.draw_slot_%d" % slot))

    # Section 6.3: the archive header and its length; the ciphertext needs
    # ChaCha20-Poly1305, which is not in the standard library.
    f = v("archive.archive_file")
    image = v("archive.image")
    salt = bytes([0x77] * 32)
    c.eq("archive header", f[:52], b"WFSSARCH\x01" + bytes(7) + salt + len(image).to_bytes(4, "big"))
    c.eq("archive length", len(f), 52 + len(image) + 16)
    c.eq("archive tmp name", c.s("archive.tmp_name"), "archive.tmp.0123456789abcdef")
    # The image starts with the device record, then the settings, then the
    # number of pairs (section 6.4).
    c.eq("image settings", image[40:40 + 136], v("archive.settings"))
    c.eq("image pairs", image[176], 1)
    c.eq("image pair record", image[177 + 420:], v("archive.pair_record"))
    # Section 6.5: a record of 792 bytes; a pair made by pairing asks for
    # the screen and for control, with the limit of 30 minutes; the second
    # record differs only in bytes 788 to 791 (always, without confirmation,
    # 4 hours, also while in use). Section 6.7: the switch is bit 5 of byte 1.
    rec = v("archive.pair_record")
    free = v("archive.pair_record_without_confirmation")
    c.eq("pair record length", len(rec), 792)
    c.eq("pair record permissions", rec[788:792], bytes([1, 1, 0, 0]))
    c.eq("record without confirmation", free, rec[:788] + bytes([2, 2, 2, 1]))
    st = v("archive.settings")
    st2 = v("archive.settings_without_confirmation")
    c.eq("settings without the switch", st[1] & 0x20, 0)
    c.eq("settings with the switch", st2, st[:1] + bytes([st[1] | 0x20]) + st[2:])

    if len(sys.argv) > 2:
        with open(path, "rb") as f:
            digest = hashlib.sha256(f.read()).hexdigest()
        with open(sys.argv[2], "r", encoding="ascii") as f:
            spec = f.read()
        named = re.findall(r"SHA-256 of `WFSS_VECTORS.txt`: `([0-9a-f]{64})`", spec)
        c.eq("one SHA-256 of the file in the specification", len(named), 1)
        c.eq("the SHA-256 in the specification", named[:1], [digest])

    if c.failed:
        for w in c.failed:
            print("vectors_check: MISMATCH " + w)
        print("vectors_check: %d of %d checks failed" % (len(c.failed), c.count))
        return 1
    print("vectors_check: %d checks of the vectors from the formulas of the specification: ok" % c.count)
    return 0


if __name__ == "__main__":
    sys.exit(main())
