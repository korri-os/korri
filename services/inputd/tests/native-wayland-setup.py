import http.client
import json
import socket


class Local(http.client.HTTPConnection):
    def connect(self):
        self.sock = socket.socket(socket.AF_UNIX)
        self.sock.settimeout(self.timeout)
        self.sock.connect("/run/korrid-cli/cli.sock")


def rpc(name, payload):
    with_response = Local("localhost", timeout=20)
    try:
        body = json.dumps({"_tag": "system.onboarding." + name, "payload": payload})
        with_response.request("POST", "/rpc", body, {"Content-Type": "application/json"})
        response = with_response.getresponse()
        assert response.status == 200, (name, response.status)
        result = json.load(response)["outcome"]
        assert result["_tag"] == "Ok", (name, result["_tag"])
        return result["payload"]
    finally:
        with_response.close()


shown = rpc("recovery-words", {})
rpc("confirm-words", {"words": [shown["words"].split()[i - 1] for i in shown["confirmPositions"]]})
