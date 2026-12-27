# RFM-Radio code style

## General

- Apply these rules to the code you add or change. Leave unrelated code
  in the same file untouched.
- Leave one blank line before and after control-flow blocks at the same
  nesting level. This includes consecutive guards, early returns,
  loops, switch/match, try, synchronized and standalone lock scopes.
  Keep a leading comment with the block it describes.
- Skip the blank line directly inside opening and closing braces. Keep
  connected clauses together (`else if`, `else`, `catch`, `finally`, `do … while`).
- Preserve short-circuit evaluation, side effects and lock lifetimes. Keep
  repeated checks inside their loop. Review spacing after formatting.

## Java

Match the surrounding indentation, including the file's choice of tabs or spaces.

- Always use braces for Java `if`, `else if` and `else` bodies, even for a
  single statement such as `return`, `throw`, `break` or `continue`. Put the
  body on its own indented line.
- When a Java method or constructor argument list wraps, break immediately
  after `(`, put each argument on its own line and place `)` on a new line
  at the indentation of the line containing `(`. Keep a trailing `;` with
  the closing parenthesis. Apply this independently to nested calls.
- A call with a block lambda and short, simple arguments may use compact
  formatting regardless of the lambda's position. Keep preceding arguments
  on the line with `-> {` and following arguments on the line with `}`.
  Indent the lambda body one level. Use the expanded layout if either
  line becomes hard to read.
- In Java, prefer writing a single-use condition directly in the `if`.
  When it wraps, put `if (` on its own line and align the closing `) {`
  with `if`. Put each operand on its own indented line, with `&&` or `||`
  at the end of the preceding line. Indent nested groups one level further.
- Use a Java `final boolean` when the result is reused or the name helps
  explain the logic. For multiline assignments, use the same layout with
  `= (` at the end of the first line and `);` aligned with the declaration.
- When a ternary expression wraps, keep the condition on the first line.
  Start the next two lines with `?` and `:` at the same continuation indent.

## Rust

- Format Rust code with `cargo fmt`. Run `cargo fmt --check` in `fmbin-rs/`
  to verify the same formatting check used in CI.
- In Rust, keep the `if` header on one line. If rustfmt would wrap the
  condition, name the decision with a local `let` immediately above the
  branch. For a long fallible call, bind its result first so the pattern
  match stays short.
- Prefer module-qualified names such as `parser::`, `qcom_controls::`,
  `protocol::` and `v4l2::` over long multiline `use { ... }` lists.
- Use doc comments (`///` for items and `//!` for modules) to explain
  hardware invariants, byte layouts and driver quirks.

## Examples

### Java calls and early returns

Avoid packing arguments and a guard together.

```java
final int size = AudioTrack.getMinBufferSize(format.sampleRateHz(),
        AudioFormat.CHANNEL_OUT_STEREO, AudioFormat.ENCODING_PCM_16BIT);
if (size <= 0) return;
startPlayback(size);
```

Prefer one argument per line and a blank line on each side of the guard.

```java
final int size = AudioTrack.getMinBufferSize(
        format.sampleRateHz(),
        AudioFormat.CHANNEL_OUT_STEREO,
        AudioFormat.ENCODING_PCM_16BIT
);

if (size <= 0) {
    return;
}

startPlayback(size);
```

### Java calls with a lambda and short arguments

```java
stopSessionAsync(session, result -> {
    if (mLaunchOwner == callback) {
        callback.onError(error);
    }
});

new Thread(() -> {
    worker.unblock();
    session.stopAsync();
    session.clearHistory();
}, "FmLoopbackStop").start();
```

### Java conditions

Keep the nested alternatives together inside the single-use condition.

```java
if (
        "hci_qcom".equals(nativeBackend) &&
        !stopping &&
        !exited &&
        (
            requestQueue.isEmpty() ||
            !"search_cancel".equals(requestQueue.peek().getCommand())
        )
) {
    requestQueue.addFirst(new Request("search_cancel", 3000));
}
```

When a separate boolean is useful, use the same layout.

```java
final boolean inputSilenced = (
        Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q &&
        mRecordingAudioRecord != null &&
        isSilenced(mRecordingAudioRecord)
);
```

### Java ternary expressions

```java
final int timeout = mDriverKind == TunerDriver.HCI_QCOM
        ? 6000
        : 4000;
```

### Rust conditions

Name the decision so the guard fits on one line after `rustfmt`.

```rust
let pi = u16::from_le_bytes([params[0], params[1]]);
let ignore_tags = s.station_pi.is_some_and(|known| pi != 0 && known != pi)
    || s.last_rt_plus == Some(repacked);

if ignore_tags {
    return;
}

s.last_rt_plus = Some(repacked);
```
