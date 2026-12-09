"""Bounded external inputs, including valid stateful histories with no discarded draws."""
import base64
from hypothesis import strategies as st

from .protocol_scenarios import MAX_SIZE, PROFILE, SYNC

TEXT = st.one_of(st.sampled_from(["", "\0", "Привет 🌍", "a\r\n:b\\c", "é漢字"]),
                 st.text(alphabet=st.characters(blacklist_categories=("Cs",)), max_size=32))
SIZE = st.sampled_from([0, 1, 3, 4, 5, 1024, MAX_SIZE])
MESSAGES = st.fixed_dictionaries({
    "text": TEXT,
    "binary_b64": st.one_of(st.sampled_from([b"", b"\0", b"\0\xff\x80\0"]),
                             st.binary(max_size=64)).map(lambda b: base64.b64encode(b).decode()),
    "size": SIZE,
    "type": st.sampled_from(["text", "image", "files"]),
})


def connection(login, name, *, binary=True, echo=True, limit=None):
    return [{"op": "connect", "login": login, "client": name, "binary": binary, "echo": echo, "limit": limit},
            {"op": "subscribe", "client": name}]


def initial(version, *, limit=None, echo=True):
    actions = [{"op": "login", "user": user, "login": login}
               for user, login in [("owner", "a"), ("owner", "b"), ("outsider", "x")]]
    actions += connection("a", "sender", echo=echo, limit=0)
    actions += connection("b", "receiver", limit=limit)
    actions += connection("b", "legacy", binary=False)
    actions += connection("x", "foreign")
    return {"format_version": 1, "profile": PROFILE, "stomp_version": version,
            "synchronization": SYNC, "users": ["owner", "outsider"], "actions": actions}


@st.composite
def publication(draw, version, kind, targets=None):
    return {"op": "publish", "client": "sender", "kind": kind,
            "targets": [] if kind == "legacy" else (targets if targets is not None else draw(st.lists(
                st.sampled_from(["sender", "receiver", "legacy", "foreign", "unknown"]), min_size=1, max_size=7))),
            "messages": draw(st.lists(MESSAGES, min_size=2, max_size=3)),
            "chunks": draw(st.lists(st.integers(1, 200), max_size=12)),
            "crlf": draw(st.booleans()) if version == "1.2" else False}


@st.composite
def wire_scenarios(draw, version, kind):
    scenario = initial(version, limit=draw(st.sampled_from([None, 0, 1, 4, MAX_SIZE])), echo=draw(st.booleans()))
    scenario["actions"].append(draw(publication(version, kind)))
    return scenario


@st.composite
def lifecycle_scenarios(draw, version):
    scenario = initial(version)
    actions = scenario["actions"]
    # Every history covers all transitions; generated order and data remain shrinkable.
    order = draw(st.permutations(["subscription", "connection", "login"]))
    receiver, login = "receiver", "b"
    old = "receiver"
    for index, change in enumerate(order):
        if change == "subscription":
            actions.append({"op": "unsubscribe", "client": receiver})
            actions.append(draw(publication(version, "targeted", [receiver, "foreign", "unknown"])))
            actions.append({"op": "subscribe", "client": receiver})
        elif change == "connection":
            actions.append({"op": "disconnect", "client": receiver})
            old, receiver = receiver, f"reconnected{index}"
            actions += connection(login, receiver)
        else:
            actions.append({"op": "logout", "login": login})
            old, receiver, login = receiver, f"relogged{index}", f"login{index}"
            actions.append({"op": "login", "user": "owner", "login": login})
            actions += connection(login, receiver)
        actions.append(draw(publication(version, "targeted", ["sender", receiver, old, "foreign"])))
    return scenario
