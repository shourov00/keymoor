import { useEffect, useState } from "react";
import { Mark } from "../app/App";
import { handBack, prepareGoogle, signInWithGoogle } from "../app/google";
import { product } from "../product";
import { Spinner } from "../ui";
import { GoogleButton } from "../ui/google";

/** In the user's own browser: signs in for the window of an app, which cannot. */
export function HandBack({ secret, project }: { secret: string; project: string }) {
  const [state, set] = useState<"ask" | "busy" | "done">("ask");
  const [error, setError] = useState("");
  useEffect(prepareGoogle, []);
  const go = async () => {
    set("busy");
    setError("");
    try {
      await handBack(secret, { account: await signInWithGoogle(JSON.parse(project), true) });
      set("done");
    } catch (e) {
      const { kind, message } = e as { kind?: string; message: string };
      set("ask");
      if (kind === "forbidden") setError(`This page is too old. Go back to ${product.name} and start again.`);
      else if (kind !== "cancelled") setError(message);
    }
  };
  return (
    <div className="gate">
      <form onSubmit={(e) => e.preventDefault()}>
        <Mark size={40} />
        <h1>{state === "done" ? "You are signed in" : `Sign in to ${product.name}`}</h1>
        <p className="soft">{state === "done" ? `Close this page and go back to ${product.name}.` : "Google signs people in only in a browser, not in the window of an app. What it answers goes straight to the app on this device."}</p>
        {error && <p className="fielderror" role="alert">{error}</p>}
        {state === "ask" && <GoogleButton onClick={() => void go()} />}
        {state === "busy" && <Spinner label="Waiting for Google" />}
      </form>
    </div>
  );
}
