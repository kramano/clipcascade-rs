"""Execute the same sanitized scenario and oracle against either disposable server."""
from contextlib import ExitStack
import json
from pathlib import Path
import time

from .client import StompClient
from .fixtures import account_scope
from .protocol_scenarios import advance, body, dumps, json_value, recipients, validate, wire


def snapshot(client, expected):
    deadline = time.monotonic() + 5
    while True:
        frame = client.receive(max(0, deadline - time.monotonic()))
        assert frame.command == "MESSAGE"
        value = json.loads(frame.body)
        assert value.get("_cc_control") == "relay-recipients"
        assert value["format"] == "ccb1" and value["version"] == 1
        peers = value["recipients"]
        ids = {p["id"] for p in peers}
        assert len(ids) == len(peers)
        if len(ids) == expected:
            return ids


def await_probe(client, token):
    deadline = time.monotonic() + 5
    while True:
        frame = client.receive(max(0, deadline - time.monotonic()))
        assert frame.command == "MESSAGE"
        value = json.loads(frame.body)
        if value.get("_cc_control") == "relay-recipients":
            continue
        assert client.is_probe(value), "Unexpected clipboard data before synchronization marker"
        if value["payload"] == token:
            return


class Replay:
    def __init__(self, accounts, stack, version):
        self.accounts, self.stack, self.version = accounts, stack, version
        self.users, self.http, self.sockets, self.ids = {}, {}, {}, {}
        self.logins, self.clients = {}, {}
        self.probes = set()
        self.trace = []

    def barrier(self, name, step):
        c = self.clients[name]
        token = f"property-barrier-{step}"
        self.probes.add(token)
        self.sockets[name].send_probe(token)
        witnesses = {n for n, v in self.clients.items()
                     if v["active"] and v["subscribed"] and v["user"] == c["user"]
                     and (n != name or c["echo"])}
        assert witnesses, "Scenario must have a synchronization witness"
        for n in sorted(witnesses):
            await_probe(self.sockets[n], token)

    def action(self, a, step):
        op = a["op"]
        name = a.get("client")
        if op == "login":
            account = self.users[a["user"]]
            self.http[a["login"]] = self.accounts.login(account.username, account.password)
        elif op == "connect":
            headers = {"x-clipcascade-recipient-updates": "1",
                       "x-clipcascade-binary": "ccb1" if a["binary"] else "",
                       "x-clipcascade-no-self-echo": "false" if a["echo"] else "true",
                       "x-clipcascade-receive-limit": "unlimited" if a["limit"] is None else str(a["limit"])}
            client = StompClient(self.http[a["login"]], headers, version=self.version, probe_tokens=self.probes)
            self.stack.callback(client.close)
            self.sockets[name] = client
        elif op == "subscribe":
            self.sockets[name].subscribe(updates=False)
            owner = self.clients[name]["user"]
            others = {n for n, c in self.clients.items()
                      if c["active"] and c["subscribed"] and c["user"] == owner}
            seen = snapshot(self.sockets[name], len(others) + 1)
            added = seen - {self.ids[n] for n in others}
            assert len(added) == 1, "Subscription did not add exactly one symbolic peer"
            self.ids[name] = added.pop()
        elif op == "unsubscribe":
            self.sockets[name].send("UNSUBSCRIBE", {"id": "clipboard"})
        elif op == "disconnect":
            client = self.sockets[name]
            client.send("DISCONNECT", {"receipt": "property-disconnect"})
            deadline = time.monotonic() + 5
            while True:
                frame = client.receive(max(0, deadline - time.monotonic()))
                if frame.command == "RECEIPT":
                    assert frame.headers["receipt-id"] == "property-disconnect"
                    break
                assert frame.command == "MESSAGE" and json.loads(frame.body).get("_cc_control") == "relay-recipients"
            client.close()
        elif op == "logout":
            assert self.http[a["login"]].request("POST", "/logout").status_code == 302
            for n, c in self.clients.items():
                if c["active"] and c["login"] == a["login"]:
                    self.sockets[n].assert_closed()
            response = self.http[a["login"]].request("GET", "/whoami")
            assert response.status_code in (302, 401, 403)
        elif op == "publish":
            targets = ["unknown-property-peer" if t == "unknown" else self.ids[t] for t in a["targets"]]
            for chunk in wire(a, targets):
                self.sockets[name].ws.send_binary(chunk)
            observed = []
            for m in a["messages"]:
                wanted = recipients(self.clients, name, a["kind"], a["targets"], m["size"])
                for n in sorted(wanted):
                    frame = self.sockets[n].message()
                    if a["kind"] == "ccb1":
                        assert frame.headers["content-type"].startswith("application/octet-stream")
                        assert frame.body == body(a["kind"], m), "Opaque CCB1 bytes changed"
                    else:
                        assert json.loads(frame.body) == json_value(m), "JSON envelope changed"
                observed.append(sorted(wanted))
            # Processing confirmation also works when every generated recipient is filtered.
            self.barrier(name, step)
            for n, c in self.clients.items():
                if c["active"]:
                    self.sockets[n].assert_quiet(timeout=0.5)
            self.trace.append({"step": step, "op": op, "recipients": observed})
        advance(self.logins, self.clients, a)
        if op == "unsubscribe":
            self.barrier(name, step)
            self.sockets[name].assert_quiet(timeout=0.5)
        if op != "publish":
            self.trace.append({"step": step, "op": op, "completed": True})


def execute(scenario, admin, base_url, *, failure_path=None):
    """The context is inside each invocation, never a per-test Hypothesis fixture."""
    validate(scenario)
    replay = None
    step = -1
    try:
        with account_scope(admin, base_url) as accounts, ExitStack() as stack:
            replay = Replay(accounts, stack, scenario["stomp_version"])
            replay.users = {u: accounts.create() for u in scenario["users"]}
            for step, action in enumerate(scenario["actions"]):
                replay.action(action, step)
            return replay.trace
    except BaseException:
        if failure_path is not None:
            path = Path(failure_path)
            path.parent.mkdir(parents=True, exist_ok=True)
            # Overwrite the last failing candidate, including shrinking and final recheck.
            # No exception text, HTTP objects, cookies, generated IDs or credentials survive.
            temporary = path.with_suffix(".tmp")
            temporary.write_text(dumps(scenario), encoding="utf-8")
            temporary.replace(path)
            path.with_suffix(".trace.json").write_text(json.dumps({
                "failed_step": step, "observations": replay.trace if replay else [],
            }, indent=2) + "\n", encoding="utf-8")
        raise
