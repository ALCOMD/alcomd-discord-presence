"""Exercise the native process with isolated settings and no Discord activity."""

import json
import subprocess
import sys
from pathlib import Path
from tempfile import TemporaryDirectory


def frame(key, method, params):
    body = json.dumps(dict(id=key, method=method, params=params)).encode()
    return len(body).to_bytes(4, "little") + body


def exercise(program, directory):
    hello = dict(protocol=1, extensionId="com.vrclearn.alcomd-discord-presence",
                 instanceId="smoke", packageDigest="a" * 64,
                 runMode="on_demand", dataDirectory=str(directory))
    page = dict(extensionId=hello["extensionId"], pageId="presence",
                sessionId="test", locale="en-US")
    values = dict(show=False, guiOnly=False, project=True, version=False, count=False, custom="Test")
    requests = (frame("1", "hello", hello) + frame("2", "pages.open", page)
                + frame("3", "pages.dispatch", dict(page, action="save", values=values))
                + frame("4", "shutdown", {}))
    raw = subprocess.run([program], input=requests, capture_output=True, timeout=5, check=True).stdout
    replies = []
    while raw:
        n = int.from_bytes(raw[:4], "little")
        assert 0 < n <= len(raw) - 4
        replies.append(json.loads(raw[4:4 + n]))
        raw = raw[4 + n:]
    assert [message["id"] for message in replies] == ["1", "2", "3", "4"], replies
    assert replies[0]["result"] == hello
    assert replies[1]["result"]["nodes"] and replies[2]["result"]["nodes"]
    assert replies[3]["result"] == {}
    assert json.loads((directory / "settings.json").read_bytes())["project"] is True


if __name__ == "__main__":
    with TemporaryDirectory() as root:
        exercise(Path(sys.argv[1]).resolve(), Path(root))
