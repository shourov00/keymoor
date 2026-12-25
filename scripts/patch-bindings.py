#!/usr/bin/env python3
"""Lets a cancelled Swift task stop the Rust work it waits for.

The generated code ignores cancellation, so a cancelled connection attempt would go on until its
timeout. Fails if the generated code no longer looks as expected.
"""
import re
import sys

path = sys.argv[1]
text = open(path).read()


def replace(old, new, count=1):
    global text
    if text.count(old) != count:
        sys.exit(f"{path}: the generated code changed, expected {count}x: {old.strip()[:80]}")
    text = text.replace(old, new)


replace('fatalError("Cancellation not supported yet")', "throw CancellationError()")
replace("    pollFunc: (UInt64, @escaping UniffiRustFutureContinuationCallback, UInt64) -> (),\n",
        "    pollFunc: (UInt64, @escaping UniffiRustFutureContinuationCallback, UInt64) -> (),\n"
        "    cancelFunc: (@Sendable (UInt64) -> ())? = nil,\n")
replace("""    defer {
        freeFunc(rustFuture)
    }
    var pollResult: Int8;
""", """    let guardian = FutureGuardian()
    defer {
        guardian.end { freeFunc(rustFuture) }
    }
    return try await withTaskCancellationHandler {
    var pollResult: Int8;
""")
replace("""        { completeFunc(rustFuture, $0) },
        errorHandler: errorHandler
    ))
}
""", """        { completeFunc(rustFuture, $0) },
        errorHandler: errorHandler
    ))
    } onCancel: {
        if let cancelFunc { guardian.run { cancelFunc(rustFuture) } }
    }
}

/// The Rust side must not hear about a future that was freed already.
private final class FutureGuardian: @unchecked Sendable {
    private let lock = NSLock()
    private var ended = false
    func run(_ f: () -> Void) { lock.withLock { if !ended { f() } } }
    func end(_ f: () -> Void) { lock.withLock { ended = true; f() } }
}
""")

# Calls that cannot throw have no way to report that they were cancelled, so they finish.
text, n = re.subn(
    r"(try  await uniffiRustCallAsync\((?:(?!uniffiRustCallAsync).)*?pollFunc: (ffi_\w+_rust_future_)poll_(\w+),\n)",
    lambda m: f"{m[1]}            cancelFunc: {{ {m[2]}cancel_{m[3]}($0) }},\n", text, flags=re.S)
if n < 40:
    sys.exit(f"{path}: only {n} asynchronous calls found")
open(path, "w").write(text)
