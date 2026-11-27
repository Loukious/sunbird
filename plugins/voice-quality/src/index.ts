// @description Tune outgoing Opus, microphone format and gain in Windows Desktop Phoenix
// @version 0.2.2

const voice = phoenix.voiceQuality;
if (voice) {
  const settings = phoenix.settings.define({
    ...(voice.bitrate && {
      bitrate: {
        type: "select",
        title: "Opus bitrate target",
        description: "Higher targets use more bandwidth. The full 384 kbps target requires a stereo encoder. Rejoin voice to apply.",
        options: [
          { value: "0", label: "Discord default" },
          { value: "128", label: "128 kbps" },
          { value: "192", label: "192 kbps" },
          { value: "256", label: "256 kbps" },
          { value: "384", label: "384 kbps" },
        ],
        onChange: apply,
      },
    }),
    ...(voice.channels && {
      channels: {
        type: "select",
        title: "Microphone channels",
        description: "Forced stereo preserves both channels from a stereo microphone. Rejoin voice to apply.",
        options: [
          { value: "auto", label: "Discord default" },
          ...(voice.forceStereo ? [{ value: "stereo", label: "Forced stereo and mono-downmix bypass" }] : []),
          { value: "mono", label: "Mono downmix" },
        ],
        onChange: apply,
      },
    }),
    ...(voice.sampleRate && {
      sampleRate: {
        type: "switch",
        title: "Forced 48 kHz",
        description: "Selects Phoenix’s 48 kHz microphone processing mode. Rejoin voice to apply.",
        default: false,
        onChange: apply,
      },
    }),
    ...(voice.setHighPassBypass && {
      highPassBypass: {
        type: "switch",
        title: "Bypass microphone high-pass filter",
        description: "Keep low frequencies in microphone audio. This can also preserve rumble, hum and handling noise.",
        default: false,
        onChange: bypass => voice.setHighPassBypass?.(bypass),
      },
    }),
    ...(voice.setMicrophoneGain && {
      microphoneGain: {
        type: "select",
        title: "Microphone gain",
        description: "Applies channel-aware gain and bypasses Discord’s high-pass filter. High gain can clip.",
        default: "0",
        options: [
          { value: "0", label: "Discord default" },
          ...Array.from({ length: 10 }, (_, index) => ({ value: String(index + 1), label: `${index + 1}×` })),
        ],
        onChange: value => voice.setMicrophoneGain?.(Number(value)),
      },
    }),
  });

  function apply(): void {
    const channels = settings.channels;
    const format = channels === "mono" || (channels === "stereo" && voice?.forceStereo) ? channels : "auto";
    if (!voice?.configure(Number(settings.bitrate ?? 0), format, settings.sampleRate ?? false)) {
      phoenix.log.warn("Voice quality settings could not be applied on this build.");
    }
  }

  apply();
  voice.setHighPassBypass?.(settings.highPassBypass ?? false);
  voice.setMicrophoneGain?.(Number(settings.microphoneGain ?? "0"));
}
