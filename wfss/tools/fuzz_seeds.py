#!/usr/bin/env python3
# Seed inputs of the fuzz targets, written as files into <corpus>/<target>/:
# for the seven targets of wfss-wire one valid encoding of each format (the
# tables of the specification; for "control" records of the control
# channel in clear, of T and of R, section 19; for "media" datagrams of the
# media channel in clear and GROUP, sections 23 to 27; for "video" the
# frames of x264 and x265 of crates/wfss-wire/tests/data/video, section 24.5,
# after the two bytes that choose their CONFIG); for "ingress" (the connection
# machine of T, wfss-core) streams of choices that reach a whole handshake
# and a Refuse (the encoding is in crates/wfss-core/src/fuzz.rs, whose test
# the_seeds_reach_their_paths runs the same two streams); for "pair" (the
# machines of R and of T against each other, crates/wfss-core/src/
# fuzz_pair.rs) a run without faults and runs with resets, crashes and
# failed writes, without and with the copy; for "session" (the session
# machine against a peer written by the stream, crates/wfss-core/src/
# fuzz_session.rs), for "media_r" (the media machine of R against a T
# written by the stream, crates/wfss-core/src/fuzz_media_r.rs) and for
# "media_t" (the media machine of T against honest machines of R,
# crates/wfss-core/src/fuzz_media_t.rs), for "grant" (WFSS-control
# between two honest pairs of sessions, crates/wfss-core/src/fuzz_grant.rs)
# and for "writer" (the archive writer against a shadow model,
# crates/wfss-core/src/fuzz_writer.rs) the first streams of their unit
# tests. The corpus is
# generated: it is not kept in the sources. Standard library only. ASCII
# only.
# SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).
#
# Usage: python3 -I tools/fuzz_seeds.py fuzz/corpus

import hashlib
import os
import struct
import sys

out = sys.argv[1]
r = lambda n, b=0x41: bytes([b]) * n
def w(t, name, data):
    d = os.path.join(out, t); os.makedirs(d, exist_ok=True)
    open(os.path.join(d, name), "wb").write(data)
hdr = lambda t: bytes([0xA5, t, 0, 0])
w("handshake", "hello", hdr(1) + r(64))
w("handshake", "challenge", hdr(2) + r(32))
w("handshake", "init", hdr(0x10) + r(1360))
w("handshake", "resp", hdr(0x11) + r(1232))
w("handshake", "refuse", hdr(0x12) + b"\x01" + bytes(11) + r(16))
ip = bytes([7, 3]) + struct.pack(">HHHH", 3840, 2160, 60, 1400) + struct.pack(">IHB", 9, 5000, 1) + r(16) + bytes(31)
w("handshake", "init_payload", ip)
addr = bytes(12) + bytes([10, 0, 0, 7])
rp = bytes([0, 3, 1, 0]) + struct.pack(">HI", 1200, 5) + struct.pack(">IBBH", 128000, 20, 2, 376) + r(16) + struct.pack(">Q", 3) + addr + struct.pack(">H", 14114) + bytes(4)
w("handshake", "resp_payload_0", rp)
w("handshake", "resp_payload_1", bytes([1]) + bytes(17) + r(16) + struct.pack(">Q", 3) + bytes(22))
chain = r(32, 1) + bytes(32) + bytes(15 * 16) + r(16, 2) + bytes(32) + bytes([0, 0]) + struct.pack(">Q", 0)
assert len(chain) == 362
w("chain", "chain", chain)
pair = r(32, 9) + b"Marco" + bytes(27) + chain + chain + bytes([1, 1])
assert len(pair) == 790
w("records", "pair", pair)
settings = bytes([4, 0x1A, 1]) + bytes(5) + b"wg0" + bytes(13) + bytes(112)
assert len(settings) == 136
w("records", "settings", settings)
w("records", "key_file", b"WFSSKEY1" + r(60))
img0 = r(40, 0xD0) + settings + b"\x00"
img1 = r(40, 0xD0) + settings + b"\x01" + r(420, 3) + pair
w("archive", "image0", img0)
w("archive", "image1", img1)
w("archive", "archive1", b"WFSSARCH\x01" + bytes(7) + r(32, 7) + struct.pack(">I", len(img1)) + r(len(img1), 0xCC) + r(16, 0xEE))
# control: 240 bytes of frames (type, length, content), then PADDING.
pad = lambda b: b + bytes(240 - len(b))
w("control", "t_state_ping_view", pad(bytes([0x31, 3, 1, 0, 3, 0x34, 4, 1, 2, 3, 4, 0x28, 1, 1])))
w("control", "r_ack_pong_rekey", pad(bytes([0x33, 2, 0, 3, 0x35, 4, 1, 2, 3, 4, 0x27, 223, 1, 0, 6]) + r(220, 0x5A)))
w("control", "r_commands", pad(bytes([0x01, 4, 1, 2, 3, 4, 0x05, 3, 0, 4, 1, 0x07, 0])))
w("control", "t_forget_bye", pad(bytes([0x2E, 0, 0x2F, 1, 8])))
# The commands of part 5 at the limits of section 33.2: MOUSE_REL -4096 and
# 4096, SCROLL -1920 and 1920, BUTTON 5, KEY Right GUI, TEXT with a two-byte
# character and ZWJ, VIDEO_WANTED 1.
w("control", "r_commands_limits", pad(bytes([0x02, 4, 0xF0, 0x00, 0x10, 0x00, 0x04, 4, 0xF8, 0x80, 0x07, 0x80,
                                             0x03, 2, 5, 1, 0x05, 3, 0, 0xE7, 1,
                                             0x06, 7, 1, 0x63, 0xC3, 0xA9, 0xE2, 0x80, 0x8D, 0x08, 1, 1])))
setup = bytes([0, 1, 1, 1, 1])
hello = bytes([0, 1, 0, 1, 2, 0, 0, 0, 13, 19])
w("ingress", "happy", setup + hello + bytes([5, 0, 3, 0, 10, 0, 1]))
w("ingress", "wrong_psk", setup + hello + bytes([5, 0, 6, 0, 10, 0, 1]))
w("ingress", "flood", setup + bytes([0, 1, 3, 1]) * 40 + hello + bytes([15, 30, 0]))
# pair: the first byte chooses the copy (0) or not; then one choice per step.
w("pair", "quiet", bytes([1]))
w("pair", "faults", bytes([1] + [0, 24, 0, 27, 0, 28, 29, 0, 31, 1, 39, 5] * 6))
w("pair", "copy", bytes([0] + [0, 0, 39, 9, 0, 24, 0, 33] * 6))
# media: a REPORT towards T in clear (224 bytes), a GROUP (100 bytes), and
# towards R a VIDEO with the selector of F = 1142 in its first two bytes.
report = bytes([4, 0, 0, 0, 0, 7]) + bytes(range(26)) + bytes(224 - 32)
w("media", "report", report)
group = struct.pack(">IIQ", 1, 2, 3) + r(32, 1) + r(32, 2) + bytes([4, 4]) + bytes(12) + bytes([239, 255, 1, 1]) + struct.pack(">H", 1200)
assert len(group) == 100
w("media", "group", group)
video = struct.pack(">H", 1142) + bytes([1, 0, 0, 0, 0, 1]) + bytes([1, 1]) + struct.pack(">IHIQ", 1, 0, 100, 0) + r(100, 7) + bytes(1042)
w("media", "video", video)
# video: the first byte chooses the codec (bit 0) and the droppable flag
# (bit 7), the second the sizes (VIDEO_SIZES of crates/wfss-wire/src/fuzz.rs:
# index 1 is 64 x 64, 5 is 100 x 70) at 30 fps; then a keyframe without its
# descriptor, or another frame.
here = os.path.dirname(os.path.abspath(__file__))
fixtures = os.path.join(here, "..", "crates", "wfss-wire", "tests", "data", "video")
for name, codec, size in (("x264_cb_64x64", 0, 1), ("x264_high_64x64_b_slices_cqm", 0, 1),
                          ("x265_main_64x64_b_slices", 1, 1), ("x265_main_100x70", 1, 5)):
    with open(os.path.join(fixtures, name + ".bin"), "rb") as f:
        blob = f.read()
    at, k = 0, 0
    while at < len(blob) and k < 3:
        flag, n = blob[at], struct.unpack(">I", blob[at + 1:at + 5])[0]
        frame = blob[at + 5:at + 5 + n]
        body = frame[6:] if flag == ord("k") else frame
        drop = 0x80 if flag == ord("d") else 0
        w("video", "%s_%d" % (name, k), bytes([codec | drop, size]) + body)
        at += 5 + n
        k += 1
# session: streams of choices built as in the unit test of fuzz_session.rs
# (SHA-256 of "session" || u32 i || u32 j, 600 bytes).
for i in range(4):
    stream = b""
    j = 0
    while len(stream) < 600:
        stream += hashlib.sha256(b"session" + struct.pack(">II", i, j)).digest()
        j += 1
    w("session", "stream_%d" % i, stream)
# media_r: streams of choices built as in the unit test of fuzz_media_r.rs
# (SHA-256 of "media" || u32 i || u32 j, 1216 bytes).
for i in range(4):
    stream = b""
    j = 0
    while len(stream) < 1200:
        stream += hashlib.sha256(b"media" + struct.pack(">II", i, j)).digest()
        j += 1
    w("media_r", "stream_%d" % i, stream)
# media_t: streams of choices built as in the unit test of fuzz_media_t.rs
# (SHA-256 of "media_t" || u32 i || u32 j, 1504 bytes).
for i in range(4):
    stream = b""
    j = 0
    while len(stream) < 1500:
        stream += hashlib.sha256(b"media_t" + struct.pack(">II", i, j)).digest()
        j += 1
    w("media_t", "stream_%d" % i, stream)
# grant: streams of choices built as in the unit test of fuzz_grant.rs
# (SHA-256 of "grant" || u32 i || u32 j, 1504 bytes).
for i in range(4):
    stream = b""
    j = 0
    while len(stream) < 1500:
        stream += hashlib.sha256(b"grant" + struct.pack(">II", i, j)).digest()
        j += 1
    w("grant", "stream_%d" % i, stream)
# writer: streams of choices built as in the unit test of fuzz_writer.rs
# (SHA-256 of "writer" || u32 i || u32 j, 1216 bytes, step 7).
for i in range(4):
    stream = b""
    j = 0
    while len(stream) < 1200:
        stream += hashlib.sha256(b"writer" + struct.pack(">II", i, j)).digest()
        j += 1
    w("writer", "stream_%d" % i, stream)
