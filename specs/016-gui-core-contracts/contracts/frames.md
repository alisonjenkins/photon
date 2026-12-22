# Contract: video frames

```rust
pub trait FrameSink {
    /// The GUI's own GPU context; never a type from photon-api.
    type Gpu;
    /// The GUI owns `picture`, the decoder's own buffer.
    fn show_picture(&mut self, target: &FrameTarget, picture: CpuPicture);
    /// Hardware path. Required: a GUI must import the buffer on its own device or refuse
    /// with a named reason. On a refusal the core counts it and sends `show_picture`
    /// frames for this track from then on. The GUI owns `frame`, a lease on a decoder
    /// surface, and drops it once its GPU work on the buffer completes.
    fn show_gpu_frame(&mut self, target: &FrameTarget, frame: GpuFrame) -> GpuImport;
    fn clear(&mut self, target: &FrameTarget);
}
```

- `GpuImport` is `Imported` or `Refused(GpuRefusal)`; `GpuRefusal` names the reason
  (`NoExternalMemory`, `UnsupportedModifier`, `NotOnThisPlatform`, `UnsupportedFormat`,
  `BadLayout`, `GpuTimeout`). There is no bare
  boolean, so skipping GPU import is visible in code and in telemetry.
- A `CpuPicture` is moved to the GUI: the decoder's own buffer, planes at the decoder's
  strides, so keeping one until the renderer uploads it copies nothing (FR-020). A
  `GpuFrame` is a lease instead (R8): duplicated DMA-BUF fds, the
  layout and the decoder surface's `LeaseKey`. The decoder will not reuse the surface until
  the frame is dropped, so a GUI holds it until the GPU has read the buffer and may key an
  import cache on `key()`.
- Geometry is validated by the core before any call (sizes, strides, buffer lengths,
  `MAX_TEXTURE_SIDE` 8192).
- Counters per track: `frames_shown`, `frames_imported_gpu`, `frames_cpu_copied`
  (SC-007 reads `frames_cpu_copied`). They arrive with the GPU path (T051).
- `Unsupported<R>` is a `FrameSink` too: it drops pictures and refuses GPU frames with
  `NotOnThisPlatform`, so a GUI without a call view shows no video.
- `show_gpu_frame` needs `unsafe` in the GUI (wgpu-hal external memory). That `unsafe` is
  allowed only in one module per GUI, with a `// SAFETY:` comment, per spec 011.
- Audio has no contract here: samples never cross to a GUI (FR-021).
