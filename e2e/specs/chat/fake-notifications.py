#!/usr/bin/env python3
"""Owns org.freedesktop.Notifications on the session bus so the app shows its system notifications
here (the container has no notification service). Pure-python D-Bus (no bindings in the image).

Every Notify call gets an id (the one it replaces, else a new one) and prints "notify <id>"; the
notification texts are never printed. A line "click <id>" on stdin clicks that notification the way
a desktop does: an ActivationToken signal, then ActionInvoked with the "default" action. Prints
"ready" once the name is owned."""
import os
import select
import socket
import struct
import sys

NAME = "org.freedesktop.Notifications"
PATH = "/org/freedesktop/Notifications"


def pad(buf, n):
    return buf + b"\0" * ((-len(buf)) % n)


def string(s, sig=False):
    b = s.encode()
    return (struct.pack("<B", len(b)) if sig else struct.pack("<I", len(b))) + b + b"\0"


def field(fields, code, typ, val):
    fields = pad(fields, 8) + struct.pack("<B", code) + string(typ, True)
    if typ == "u":
        return pad(fields, 4) + struct.pack("<I", val)
    return fields + (string(val, True) if typ == "g" else string(val))


def message(kind, serial, fields, body=b""):
    head = struct.pack("<cBBBII", b"l", kind, 0, 1, len(body), serial)
    head += struct.pack("<I", len(fields)) + fields
    return pad(head, 8) + body


def call(serial, path, iface, member, dest, sig="", body=b""):
    fields = field(b"", 1, "o", path)
    fields = field(fields, 2, "s", iface)
    fields = field(fields, 3, "s", member)
    fields = field(fields, 6, "s", dest)
    if sig:
        fields = field(fields, 8, "g", sig)
    return message(1, serial, fields, body)


def reply(serial, reply_to, dest, sig="", body=b""):
    fields = field(field(b"", 5, "u", reply_to), 6, "s", dest)
    if sig:
        fields = field(fields, 8, "g", sig)
    return message(2, serial, fields, body)


def signal(serial, member, sig, body):
    fields = field(b"", 1, "o", PATH)
    fields = field(fields, 2, "s", NAME)
    fields = field(fields, 3, "s", member)
    fields = field(fields, 8, "g", sig)
    return message(4, serial, fields, body)


def header_fields(raw):
    """Header field code -> string value (only the string-typed fields are needed here)."""
    out, i = {}, 0
    while i < len(raw):
        i += (-i) % 8
        code, siglen = raw[i], raw[i + 1]
        typ = raw[i + 2:i + 2 + siglen].decode()
        i += 3 + siglen
        if typ in ("s", "o"):
            i += (-i) % 4
            (n,) = struct.unpack_from("<I", raw, i)
            out[code] = raw[i + 4:i + 4 + n].decode()
            i += 5 + n
        elif typ == "g":
            n = raw[i]
            out[code] = raw[i + 1:i + 1 + n].decode()
            i += 2 + n
        else:  # "u"
            i += (-i) % 4 + 4
    return out


def replaces_id(body):
    """`replaces_id`, the u32 after the leading app name of a Notify call."""
    (n,) = struct.unpack_from("<I", body, 0)
    return struct.unpack_from("<I", body, 4 + n + 1 + ((-(4 + n + 1)) % 4))[0]


addr = os.environ["DBUS_SESSION_BUS_ADDRESS"]
path = [kv.split("=", 1)[1] for kv in addr.split(",") if kv.startswith(("unix:path=", "path="))]
sock = socket.socket(socket.AF_UNIX)
if path:
    sock.connect(path[0])
else:  # unix:abstract=
    abstract = [kv.split("=", 1)[1] for kv in addr.split(",") if "abstract=" in kv][0]
    sock.connect("\0" + abstract)
sock.sendall(b"\0AUTH EXTERNAL " + str(os.getuid()).encode().hex().encode() + b"\r\n")
if not sock.recv(4096).startswith(b"OK"):
    sys.exit("dbus auth failed")
sock.sendall(b"BEGIN\r\n")
bus = ("/org/freedesktop/DBus", "org.freedesktop.DBus")
sock.sendall(call(1, bus[0], bus[1], "Hello", bus[1]))
body = pad(string(NAME), 4) + struct.pack("<I", 4)  # DO_NOT_QUEUE
sock.sendall(call(2, bus[0], bus[1], "RequestName", bus[1], "su", body))

print("ready", flush=True)
buf, lines, serial, last_id = b"", b"", 10, 0
stdin = sys.stdin.fileno()
while True:
    readable, _, _ = select.select([sock, stdin], [], [])
    if stdin in readable:
        data = os.read(stdin, 4096)
        if not data:
            break
        lines += data
    while b"\n" in lines:
        line, lines = lines.split(b"\n", 1)
        words = line.decode().split()
        if len(words) == 2 and words[0] == "click":
            nid = int(words[1])
            serial += 1
            sock.sendall(signal(serial, "ActivationToken", "us",
                                struct.pack("<I", nid) + string("e2e-token")))
            serial += 1
            sock.sendall(signal(serial, "ActionInvoked", "us",
                                struct.pack("<I", nid) + string("default")))
            print(f"clicked {nid}", flush=True)
    if sock not in readable:
        continue
    chunk = sock.recv(65536)
    if not chunk:
        break
    buf += chunk
    while len(buf) >= 16:
        _, kind, flags, _, body_len, msg_serial, fields_len = struct.unpack_from("<cBBBIII", buf)
        start = 16 + fields_len + (-(16 + fields_len)) % 8
        if len(buf) < start + body_len:
            break
        fields, body = header_fields(buf[16:16 + fields_len]), buf[start:start + body_len]
        buf = buf[start + body_len:]
        if kind != 1 or flags & 1 or 7 not in fields:  # only method calls that want a reply
            continue
        serial += 1
        member = fields.get(3)
        if member == "Notify":
            nid = replaces_id(body)
            if nid == 0:
                last_id += 1
                nid = last_id
            sock.sendall(reply(serial, msg_serial, fields[7], "u", struct.pack("<I", nid)))
            print(f"notify {nid}", flush=True)
        elif member == "GetCapabilities":
            caps = pad(string("actions"), 4) + string("body")
            sock.sendall(reply(serial, msg_serial, fields[7], "as", struct.pack("<I", len(caps)) + caps))
        else:
            sock.sendall(reply(serial, msg_serial, fields[7]))
