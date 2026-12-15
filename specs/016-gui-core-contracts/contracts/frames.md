# Contract: video frames

```rust
pub trait FrameSink {
    /// The GUI's own GPU context; never a type from photon-api.
    type Gpu;
    fn show_picture(&mut self, target: &FrameTarget, picture: LentPicture<'_>);
    /// Hardware path. Required: a GUI must import the buffer on its own device or refuse
    /// with a named reason. On a refusal the core counts it and sends `show_picture`
    /// frames for this track from then on.
    fn show_gpu_frame(&mut self, target: &FrameTarget, frame: GpuFrame<'_>) -> GpuImport;
    fn clear(&mut self, target: &FrameTarget);
}
```

- `GpuImport` is `Imported` or `Refused(GpuRefusal)`; `GpuRefusal` names the reason
  (`NoExternalMemory`, `UnsupportedModifier`, `NotOnThisPlatform`, `UnsupportedFormat`,
  `BadLayout`, `GpuTimeout`). There is no bare
  boolean, so skipping GPU import is visible in code and in telemetry.
- No owned frame type exists in the contract (FR-020). A GUI that wants to keep a frame
  must upload it to its GPU during the call.
- Geometry is validated by the core before any call (sizes, strides, buffer lengths,
  `MAX_TEXTURE_SIDE` 8192).
- Counters per track: `frames_shown`, `frames_imported_gpu`, `frames_cpu_copied`
  (SC-007 reads `frames_cpu_copied`). They arrive with the GPU path (T051).
- `Unsupported<R>` is a `FrameSink` too: it drops pictures and refuses GPU frames with
  `NotOnThisPlatform`, so a GUI without a call view shows no video.
- `show_gpu_frame` needs `unsafe` in the GUI (wgpu-hal external memory). That `unsafe` is
  allowed only in one module per GUI, with a `// SAFETY:` comment, per spec 011.
- Audio has no contract here: samples never cross to a GUI (FR-021).
