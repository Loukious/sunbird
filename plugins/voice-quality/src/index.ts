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
        description: voice.forceStereo
          ? "Stereo keeps both channels of a stereo microphone. Rejoin voice to apply."
          : "Applies when Discord configures the microphone. Available channels depend on your device and audio processing.",
        options: [
          { value: "auto", label: "Discord default" },
          { value: "stereo", label: voice.forceStereo ? "Forced stereo and mono-downmix bypass" : "Allow stereo capture" },
          { value: "mono", label: "Limit to mono" },
        ],
        onChange: apply,
      },
    }),
    ...(voice.sampleRate && {
      sampleRate: {
        type: "switch",
        title: "Allow 48 kHz microphone capture",
        description: "Applies when Discord configures the microphone. The media engine chooses a rate supported by your device.",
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
    const format = channels === "mono" || channels === "stereo" ? channels : "auto";
    if (!voice?.configure(Number(settings.bitrate ?? 0), format, settings.sampleRate ?? false)) {
      phoenix.log.warn("Voice quality settings could not be applied on this build.");
    }
  }

  apply();
  voice.setHighPassBypass?.(settings.highPassBypass ?? false);
  voice.setMicrophoneGain?.(Number(settings.microphoneGain ?? "0"));
}
