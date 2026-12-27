"""Stands in for Google's sign-in next to the Firestore emulator. The "ID token" is the account's name."""
import base64, http.server, itertools, json, sys, time, urllib.parse

def b64(t): return base64.urlsafe_b64encode(t.encode()).rstrip(b"=").decode()

# Each sign-in has a time of its own, which its tokens keep.
times = itertools.count(int(time.time()) - 5000)

def token(uid, signed_in):
    now, project = int(time.time()), "demo-moor"
    claims = {"iss": f"https://securetoken.google.com/{project}", "aud": project, "sub": uid, "user_id": uid, "auth_time": int(signed_in), "iat": now, "exp": now + 3600,
              "firebase": {"identities": {}, "sign_in_provider": "google.com"}}
    return b64('{"alg":"none","typ":"JWT"}') + "." + b64(json.dumps(claims)) + "."

class Handler(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        body = self.rfile.read(int(self.headers["content-length"])).decode()
        if "signInWithIdp" in self.path:
            who = urllib.parse.parse_qs(json.loads(body)["postBody"])["id_token"][0]
            at = next(times)
            answer = {"localId": who, "email": who + "@example.com", "idToken": token(who, at), "refreshToken": f"refresh-{who}-{at}", "expiresIn": "3600"}
        elif "accounts:delete" in self.path:
            json.loads(body)["idToken"]
            answer = {}
        else:
            given = urllib.parse.parse_qs(body)["refresh_token"][0]
            _, who, at = given.split("-")
            answer = {"id_token": token(who, at), "user_id": who, "refresh_token": given, "expires_in": "3600"}
        out = json.dumps(answer).encode()
        self.send_response(200)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(out)))
        self.end_headers()
        self.wfile.write(out)
    def log_message(self, *a): pass

http.server.ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), Handler).serve_forever()
