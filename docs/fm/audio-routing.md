# FM audio routing and recording

[Architecture](../architecture.md) · [Telemetry](signal-metrics.md) · [Capture checklist](../research/methodology.md)

RF control, audible playback and digital recording can fail independently. A successful tune with advancing RDS proves little about the audio route. An active FM playback path does not prove that a new recorder is reading FM.

**Current source.** [FMService](../../app/src/main/java/com/vlad805/fmradio/service/FMService.java) attaches an audio service on LAUNCHED before requesting tuner enable. On ENABLED it calls [AudioLifecycle.onEnabled](../../app/src/main/java/com/vlad805/fmradio/service/audio/AudioLifecycle.java), which starts the selected service once. Attachment and start are separate. The normal stop path stops audio before the driver is disabled. [AudioSelection](../../app/src/main/java/com/vlad805/fmradio/service/audio/AudioSelection.java) maps hardware and platform version to the following paths.

| Platform | Selection | Engineering implications |
|---|---|---|
|API 26+ with S610|SAMSUNG_ROUTED|[Samsung policy](../../app/src/main/java/com/vlad805/fmradio/service/audio/SamsungS610Audio.java) coordinates force-use and tuner volume. Changing volume can change captured level.|
|API 26+ with other supported tuners|QUALCOMM_ROUTED|[Qualcomm policy](../../app/src/main/java/com/vlad805/fmradio/service/audio/QualcommRoutedAudio.java) can refresh HCI audio through the tuner. Keep Slimbus control separate from stereo and soft mute.|
|Older supported Android|PCM_LOOPBACK|[LightAudioService](../../app/src/main/java/com/vlad805/fmradio/service/audio/LightAudioService.java) uses 44.1 kHz PCM and an output track. Recheck format assumptions before comparing devices.|
|No tuner|NONE|No hardware audio|

[RoutingAudioService](../../app/src/main/java/com/vlad805/fmradio/service/audio/RoutingAudioService.java) uses 48 kHz stereo PCM16 for recording. Check its source selection, preferred FM device, start and route-loss handling. For research, require a **non-null actual TYPE_FM_TUNER** before and after each read. A preferred device or an accepted audio source number alone is insufficient. Preserve both channels, original sample rate and timestamps. Disable acoustic monitoring for interstation noise. Route changes, a mono recording preference or a codec can invalidate an exact-equality experiment.

**Poco X3 Pro (vayu).** Audio service maps included `audio.primary.vayu.so` and `audio.primary.msmnile.so`. The card reported `sm8150-tavil`, mixer path `capture-fm` selected `SLIM_8_TX` and active policy input was `AUDIO_DEVICE_IN_FM_TUNER`. Route checks held throughout capture. These observations describe decoded digital audio at one route. They cannot establish output at the headphone jack, raw MPX or gain at each DSP stage.
