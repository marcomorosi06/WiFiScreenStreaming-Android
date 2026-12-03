#!/usr/bin/env python3
# Copyright (c) 2026 Marco Morosi
# SPDX-License-Identifier: EUPL-1.2
# Make the two network namespaces of tests/netns.rs: "wa" with 192.168.77.1/24
# and "wb" with 192.168.77.2/24, joined by a veth pair. Needs root and
# pyroute2 (pip install pyroute2). "--remove" takes them away.
# Then: WFSS_NETNS=1 cargo test --test netns
from pyroute2 import IPRoute, NetNS, netns
import sys

# Always from scratch: remove what an earlier run left.
for n in ("wa", "wb"):
    if n in netns.listnetns():
        netns.remove(n)
ip = IPRoute()
for ifn in ("va", "vb"):
    for idx in ip.link_lookup(ifname=ifn):
        ip.link("del", index=idx)
if "--remove" in sys.argv:
    sys.exit(0)

for n in ("wa", "wb"):
    netns.create(n)
ip.link("add", ifname="va", kind="veth", peer="vb")
for ifn, ns in (("va", "wa"), ("vb", "wb")):
    idx = ip.link_lookup(ifname=ifn)
    if idx:
        ip.link("set", index=idx[0], net_ns_fd=ns)
for ns, ifn, addr in (("wa", "va", "192.168.77.1"), ("wb", "vb", "192.168.77.2")):
    n = NetNS(ns)
    i = n.link_lookup(ifname=ifn)[0]
    if not any(a.get_attr("IFA_ADDRESS") == addr for a in n.get_addr(index=i)):
        n.addr("add", index=i, address=addr, prefixlen=24)
    n.link("set", index=i, state="up")
    n.link("set", index=n.link_lookup(ifname="lo")[0], state="up")
    n.close()
print("namespaces wa and wb ready")
