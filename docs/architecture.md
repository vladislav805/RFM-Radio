# How a radio request crosses the system

[Engineering index](README.md) · [Backend guide](backends/README.md) · [Audio routing](fm/audio-routing.md)

```mermaid
flowchart TD
    UI[Activity and views] -->|preference or tune| FM[FMService]
    FM --> N[NativeTunerController]
    N -->|request ID and command| R[Root fmbin]
    R -->|JSON response and state patches| N
    N --> FM
    R --> F{Backend}
    F -->|V4L2| K[Kernel radio driver]
    F -->|FM HCI| T[Vendor transport and service]
    T --> C[Receiver]
    K --> C
    C --> A[Android audio HAL and policy]
    FM -->|route and lifecycle| A
    A --> P[Playback]
    A -->|FM_TUNER where available| D[PCM capture and recording]
    FM -->|state snapshots| D
```

[FMService](../app/src/main/java/com/vlad805/fmradio/service/FMService.java) owns session coordination. [NativeTunerController](../app/src/main/java/com/vlad805/fmradio/service/fm/implementation/NativeTunerController.java) translates settings into requests. The [native protocol](../fmbin-rs/README.md#protocol-summary) reads `<id>\t<command>\n` on stdin. Stdout carries JSON lines for ready, responses, partial state and events. Keep logging on stderr. A response completes its request ID. A later tune event can confirm or supersede an optimistic selection.

The [Rust backend trait](../fmbin-rs/src/backend/mod.rs) is shared. Its implementations retain different units, data paths, readiness events and control support. [Backend selection](backends/README.md) chooses the receiver path. It cannot prove the digital capture route. Codec JNI code handles recordings, separate from the receiver executable.

## Follow one stereo request

1. Stored intent is a user choice. It can survive service shutdown. Android resolves `tuner_stereo_mode` against the detected driver at startup and on live changes. HCI translates it to a [four-byte request](fm/stereo-blend.md). Only V4L2 repeats the stereo request after a spacing change.
2. The helper can acknowledge or reject a command. An accepted opcode only shows that the corresponding command path returned success. Without a getter, language such as “requested” is more accurate than “read back”.
3. [Tuner observations](fm/signal-metrics.md) arrive at several rates. Native deduplication and Android state merging mean omitted fields generally retain prior values. An explicit clear is different. Never overwrite user intent with a momentary report.
4. A recording carries decoded audio plus sampled state history. Rapid audio changes may be absent from that history. Trace the [PCM route](fm/audio-routing.md) before attributing a channel change to the receiver.

## Testing boundaries

Host tests can check framing, byte order, signedness, masks, validation, timeouts, state transitions and late callbacks. A device is required for library loading, vendor command acceptance, seek ordering, live RDS, mixer routing and real audio behavior. The [measurement procedure](research/methodology.md) covers these checks. A controlled transmitter is needed to measure true separation and distortion under repeatable RF conditions.
