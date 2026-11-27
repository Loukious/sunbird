// @description Tune Windows screen-share video, shared audio and packet pacing
// @version 0.2.7

const share = phoenix.screenshare;
if (share) {
  const rates = [250, 500, 750, 1000, 1500, 2000, 3000, 4000, 5000, 6000, 8000, 10000, 12000, 15000, 20000]
    .map(kbps => ({ value: String(kbps), label: `${kbps / 1000} Mbps` }));
  const encoderRates = [
    { value: "0", label: "Discord default" },
    ...rates,
  ];
  const settings = phoenix.settings.define({
    ...(share.videoQuality !== false && {
      custom: {
        type: "switch",
        title: "Custom screen-share quality",
        description: "Apply the bitrate and frame-rate settings to outgoing screen shares, including an active share.",
        default: false,
        onChange: () => apply(true),
      },
      minimum: {
        type: "select",
        title: "Minimum bitrate",
        description: "The requested bitrate floor.",
        default: "500",
        options: rates,
        onChange: () => apply(true),
      },
      target: {
        type: "select",
        title: "Target bitrate",
        description: "The requested bitrate for the encoder and stream connection.",
        default: "4000",
        options: rates,
        onChange: () => apply(true),
      },
      maximum: {
        type: "select",
        title: "Maximum bitrate",
        description: "The requested ceiling. Discord can still adapt to the connection.",
        default: "8000",
        options: rates,
        onChange: () => apply(true),
      },
      fps: {
        type: "select",
        title: "Frame rate",
        description: "Use the stream picker’s FPS or request a specific rate.",
        options: [
          { value: "0", label: "Use stream picker" },
          ...[15, 24, 30, 45, 60, 90, 120].map(fps => ({ value: String(fps), label: `${fps} FPS` })),
        ],
        onChange: () => apply(true),
      },
    }),
    ...(share.configureEncoder && {
      encoderTarget: {
        type: "select",
        title: "Encoder target",
        description: "Request a bitrate directly from the encoder. The network budget can still limit it.",
        default: "0",
        options: encoderRates,
        onChange: applyEncoder,
      },
      encoderNetworkCap: {
        type: "select",
        title: "Encoder network cap",
        description: "Set an upper limit on the network budget the encoder can use.",
        default: "0",
        options: encoderRates,
        onChange: applyEncoder,
      },
    }),
    ...(share.setKeyframeIntervalMs && {
      keyframeInterval: {
        type: "select",
        title: "Keyframe interval",
        description: "Set how often the screen-share encoder generates a keyframe. Shorter intervals can improve recovery after packet loss and use more bandwidth.",
        default: "0",
        options: [
          { value: "0", label: "Discord default" },
          ...[0.5, 1, 2, 3, 5, 10, 15, 30].map(seconds => ({ value: String(seconds * 1000), label: `${seconds} ${seconds === 1 ? "second" : "seconds"}` })),
        ],
        onChange: value => share.setKeyframeIntervalMs?.(Number(value)),
      },
    }),
    ...(share.setFrameDropBypass && {
      frameDropBypass: {
        type: "switch",
        title: "Frame-drop bypass",
        description: "Keep frames the encoder would otherwise drop for bandwidth. Applies during a share and can affect camera video too.",
        default: false,
        onChange: bypass => share.setFrameDropBypass?.(bypass),
      },
    }),
    ...(share.setPacerDrainMbps && {
      pacerDrain: {
        type: "select",
        title: "Pacer drain rate",
        description: "Set how fast the pacer drains queued outgoing media. Higher rates can cause bursts on slower connections.",
        default: "0",
        options: [
          { value: "0", label: "Discord default" },
          ...[5, 10, 15, 20].map(mbps => ({ value: String(mbps), label: `${mbps} Mbps` })),
        ],
        onChange: setPacerDrain,
      },
    }),
    ...(share.configureAudio && {
      audioBitrate: {
        type: "select",
        title: "Shared audio bitrate",
        description: "Set the Opus bitrate target for audio shared with your screen. Higher targets use more bandwidth.",
        default: "0",
        options: [
          { value: "0", label: "Discord default" },
          ...[48, 64, 96, 128, 160, 192, 256, 320, 384].map(kbps => ({ value: String(kbps), label: `${kbps} kbps` })),
        ],
        onChange: applyAudio,
      },
      audioChannels: {
        type: "select",
        title: "Shared audio channels",
        description: "Choose mono downmix or keep left and right channels from a stereo source.",
        default: "auto",
        options: [
          { value: "auto", label: "Discord default" },
          { value: "mono", label: "Mono downmix" },
          { value: "stereo", label: "Stereo" },
        ],
        onChange: applyAudio,
      },
    }),
  });

  function setPacerDrain(value: string): void {
    const mbps = Number(value);
    share?.setPacerDrainMbps?.(mbps === 5 || mbps === 10 || mbps === 15 || mbps === 20 ? mbps : 0);
  }

  function applyEncoder(): void {
    share?.configureEncoder?.(
      Number(settings.encoderTarget ?? "0"),
      Number(settings.encoderNetworkCap ?? "0"),
    );
  }

  function applyAudio(): void {
    const channels = settings.audioChannels;
    share?.configureAudio?.(
      Number(settings.audioBitrate ?? "0"),
      channels === "mono" || channels === "stereo" ? channels : "auto",
    );
  }

  function apply(showMessage = false) {
    if (share?.videoQuality === false) return;
    const minimum = Number(settings.minimum);
    const target = Number(settings.target);
    const maximum = Number(settings.maximum);
    if (share?.configure(
      settings.custom ?? false,
      Math.min(minimum, target, maximum),
      target,
      Math.max(minimum, target, maximum),
      Number(settings.fps),
    )) return;
    share?.configure(false, 0, 0, 0, 0);
    const message = "Screen-share quality is unavailable on this build.";
    if (showMessage) phoenix.ui.toast(message);
    else phoenix.log.warn(message);
  }

  apply();
  applyEncoder();
  applyAudio();
  share.setKeyframeIntervalMs?.(Number(settings.keyframeInterval ?? "0"));
  share.setFrameDropBypass?.(settings.frameDropBypass ?? false);
  setPacerDrain(settings.pacerDrain ?? "0");
}
