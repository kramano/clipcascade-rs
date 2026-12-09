"""Portable protocol inputs and independent, declarative recipient model.

This module does not import the client codec or any server implementation.
The deliberately small v1 grammar is closed: unknown fields fail validation.
"""
import base64
import binascii
import json
import re
from pathlib import Path

PROFILE = "p2s-memory-sessions"
SYNC = "ordered-probes-v1"
MAX_SIZE = 2**53 - 1


def require(condition, message):
    if not condition:
        raise ValueError(message)


def fields(value, names):
    require(type(value) is dict and set(value) == set(names.split()), "Unexpected or missing fields")


def symbol(value):
    require(type(value) is str and re.fullmatch(r"[a-z][a-z0-9_]{0,15}", value), "Invalid symbolic identity")


def binary(value):
    require(type(value) is str and len(value) <= 8192, "Invalid Base64 size/type")
    try:
        raw = base64.b64decode(value, validate=True)
    except (ValueError, binascii.Error) as error:
        raise ValueError("Invalid Base64") from error
    require(base64.b64encode(raw).decode() == value, "Noncanonical Base64")
    return raw


def recipients(clients, sender, kind, targets, size):
    """Set algebra over public scenario state, independent of production selectors."""
    source = clients[sender]
    ready = {name for name, c in clients.items() if c["active"] and c["subscribed"]}
    owners = {name for name, c in clients.items() if c["user"] == source["user"]}
    allowed = ready & owners
    if kind != "legacy":
        allowed &= set(targets)
    if kind == "ccb1":
        allowed &= {name for name, c in clients.items() if c["binary"]}
        allowed -= {sender}
    elif not source["echo"]:
        allowed -= {sender}
    within_limit = {name for name, c in clients.items()
                    if c["limit"] is None or size <= c["limit"]}
    if kind != "ccb1":
        within_limit |= {sender}
    return allowed & within_limit


def advance(logins, clients, action):
    """Validate transitions without I/O; aliases cannot overwrite live handles."""
    op = action["op"]
    if op == "login":
        require(action["login"] not in logins, "Login handle reused")
        logins[action["login"]] = {"user": action["user"], "active": True}
    elif op == "connect":
        require(action["client"] not in clients and action["client"] != "unknown", "Client handle reused or reserved")
        login = logins.get(action["login"])
        require(login is not None and login["active"], "Connect requires active login")
        clients[action["client"]] = {**action, "user": login["user"], "active": True, "subscribed": False}
    elif op == "logout":
        login = logins.get(action["login"])
        require(login is not None and login["active"], "Logout requires active login")
        login["active"] = False
        for c in clients.values():
            if c["login"] == action["login"]:
                c.update(active=False, subscribed=False)
    else:
        c = clients.get(action["client"])
        require(c is not None and c["active"], "Action requires active client")
        if op == "subscribe":
            require(not c["subscribed"], "Already subscribed")
            c["subscribed"] = True
            c["has_id"] = True
        elif op == "unsubscribe":
            require(c["subscribed"], "Not subscribed")
            c["subscribed"] = False
            require(any(v["active"] and v["subscribed"] and v["user"] == c["user"]
                        for v in clients.values()), "Unsubscribe requires a ready witness")
        elif op == "disconnect":
            c.update(active=False, subscribed=False)
        elif op == "publish":
            require(c["subscribed"], "Publication requires ready sender in v1")
            require(c["binary"] or action["kind"] == "legacy", "Targeted sender needs binary capability")
            require(all(t == "unknown" or t in clients and clients[t].get("has_id")
                        for t in action["targets"]), "Unknown target handle")
            require(any(v["active"] and v["subscribed"] and v["user"] == c["user"]
                        and (name != action["client"] or c["echo"])
                        for name, v in clients.items()), "Publication requires a synchronization witness")


def validate(value):
    fields(value, "format_version profile stomp_version synchronization users actions")
    require(type(value["format_version"]) is int and value["format_version"] == 1, "Unsupported format version")
    require(value["profile"] == PROFILE, "Unsupported profile")
    require(value["stomp_version"] in ("1.0", "1.1", "1.2"), "Unsupported STOMP version")
    require(value["synchronization"] == SYNC, "Unsupported synchronization")
    users = value["users"]
    require(type(users) is list and 1 <= len(users) <= 4, "Invalid users")
    for user in users:
        symbol(user)
    require(len(set(users)) == len(users), "Duplicate users")
    actions = value["actions"]
    require(type(actions) is list and 1 <= len(actions) <= 64, "Invalid action budget")
    logins, clients = {}, {}
    schemas = {"login": "op user login", "connect": "op login client binary echo limit",
               "subscribe": "op client", "unsubscribe": "op client", "disconnect": "op client",
               "logout": "op login", "publish": "op client kind targets messages chunks crlf"}
    for a in actions:
        require(type(a) is dict and type(a.get("op")) is str and a["op"] in schemas, "Unknown action")
        fields(a, schemas[a["op"]])
        for key in ("client", "login", "user"):
            if key in a:
                symbol(a[key])
        if a["op"] == "login":
            require(a["user"] in users, "Undeclared user")
        if a["op"] == "connect":
            require(type(a["binary"]) is bool and type(a["echo"]) is bool, "Invalid capability")
            require(a["limit"] is None or type(a["limit"]) is int and 0 <= a["limit"] <= MAX_SIZE,
                    "Invalid receive limit")
        if a["op"] == "publish":
            require(a["kind"] in ("legacy", "targeted", "ccb1"), "Invalid publication kind")
            require(type(a["targets"]) is list and len(a["targets"]) <= 16, "Invalid targets")
            for target in a["targets"]:
                symbol(target)
            require(bool(a["targets"]) == (a["kind"] != "legacy"), "Target header required only for targeted messages")
            require(type(a["crlf"]) is bool and (not a["crlf"] or value["stomp_version"] == "1.2"),
                    "CRLF requires STOMP 1.2")
            require(type(a["chunks"]) is list and len(a["chunks"]) <= 32, "Invalid partitions")
            require(all(type(n) is int and 1 <= n <= 65536 for n in a["chunks"]), "Invalid chunk length")
            require(type(a["messages"]) is list and 1 <= len(a["messages"]) <= 4, "Invalid message budget")
            for m in a["messages"]:
                fields(m, "text binary_b64 size type")
                require(type(m["text"]) is str and len(m["text"]) <= 256
                        and not any(0xD800 <= ord(ch) <= 0xDFFF for ch in m["text"]), "Invalid Unicode text")
                binary(m["binary_b64"])
                require(type(m["size"]) is int and 0 <= m["size"] <= MAX_SIZE, "Invalid content size")
                require(m["type"] in ("text", "image", "files"), "Invalid content type")
        advance(logins, clients, a)
    require(any(a["op"] == "publish" for a in actions), "Scenario has no assertions")
    return value


def dumps(value):
    text = json.dumps(validate(value), ensure_ascii=True, indent=2, sort_keys=True) + "\n"
    require(len(text.encode("utf-8")) <= 262144, "Corpus file too large")
    return text


def loads(text):
    require(len(text.encode("utf-8")) <= 262144, "Corpus file too large")
    def pairs(entries):
        result = {}
        for key, value in entries:
            require(key not in result, "Duplicate JSON key")
            result[key] = value
        return result
    return validate(json.loads(text, object_pairs_hook=pairs))


def load(path):
    with Path(path).open(encoding="utf-8") as stream:
        return loads(stream.read(262145))


def body(kind, message):
    if kind != "ccb1":
        return json.dumps(json_value(message), ensure_ascii=False, separators=(",", ":")).encode()
    # Literal framing, not the shared driver's encoder/decoder or a server codec.
    header = json.dumps({"type": message["type"], "encrypted": True,
                         "metadata": {"contentSizeBytes": message["size"]}, "extra": message["text"]},
                        ensure_ascii=False, separators=(",", ":")).encode()
    return b"CCB1" + len(header).to_bytes(4, "big") + header + binary(message["binary_b64"])


def json_value(message):
    return {"payload": message["text"], "type": message["type"],
            "metadata": {"contentSizeBytes": message["size"]}}


def wire(action, target_ids):
    newline = b"\r\n" if action["crlf"] else b"\n"
    frames = []
    for m in action["messages"]:
        payload = body(action["kind"], m)
        is_binary = action["kind"] == "ccb1"
        headers = [b"SEND", b"destination:/app/clipbinary" if is_binary else b"destination:/app/cliptext",
                   b"content-type:application/octet-stream" if is_binary else b"content-type:application/json",
                   b"content-length:" + str(len(payload)).encode()]
        if action["kind"] != "legacy":
            headers.append(b"x-clipcascade-recipients:" + ",".join(target_ids).encode("ascii"))
        frames.append(newline.join(headers) + newline * 2 + payload + b"\0")
    # Heartbeat plus coalesced frames; binary WS messages permit splitting UTF-8.
    stream = b"\n" + b"".join(frames)
    chunks, offset = [], 0
    for size in action["chunks"]:
        if offset < len(stream):
            chunks.append(stream[offset:offset + size])
            offset += size
    if offset < len(stream):
        chunks.append(stream[offset:])
    return chunks
