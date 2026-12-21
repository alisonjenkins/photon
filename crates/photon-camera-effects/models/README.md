# Vendored models

## selfie_segmentation_landscape.onnx

Google's MediaPipe Selfie Segmentation, landscape variant, as float32 ONNX. It finds the
person in a camera picture for the background effects (spec 020, lane C1). Alison chose on
2026-12-21 to keep it in the repository rather than download it on first use.

| | |
|---|---|
| Model | MediaPipe Selfie Segmentation (landscape), by Tingbo Hou, Siargey Pisarchyk and Karthik Raveendran, Google |
| Model card | <https://mediapipe.page.link/selfiesegmentation-mc> (dated May 6, 2021) |
| Original | `selfie_segmentation_landscape.tflite` in <https://github.com/google/mediapipe/tree/master/mediapipe/modules/selfie_segmentation> |
| ONNX conversion | <https://huggingface.co/onnx-community/mediapipe_selfie_segmentation_landscape> |
| Revision | `2497d5bec26c626c7b3c4edc6e1fefc21b64f6c3`, file `onnx/model.onnx` |
| Download | <https://huggingface.co/onnx-community/mediapipe_selfie_segmentation_landscape/resolve/2497d5bec26c626c7b3c4edc6e1fefc21b64f6c3/onnx/model.onnx> |
| Size | 462 338 bytes |
| SHA-256 | `7a0adcfdb1715d3b0ff0f61486d8a181c33f4a208343a5abfccbc6540e872d24` (matches the Hugging Face LFS pointer) |
| Licence | Apache License 2.0 (model card and the Hugging Face repo), text in [`LICENSE-Apache-2.0`](LICENSE-Apache-2.0); compatible with Photon's AGPL-3.0-or-later |

`src/model.rs` embeds the file and its test checks the size and the SHA-256 above, so a
changed file cannot slip in without this record changing too.

### What the graph looks like

- ONNX IR 10, opset 14, exported by PyTorch 2.5.1.
- Input `pixel_values`: float32 `[batch, 3, 144, 256]`, RGB, planar, scaled to 0..1
  (`rescale_factor` 1/255, no mean or std normalisation).
- Output `alphas`: float32 `[batch, 1, 144, 256]`, the chance that each pixel is the person,
  already through a sigmoid.
- Ops: Add, Concat, Conv, ConvTranspose, HardSwish, Mul, ReduceMean, Relu, Resize, Shape,
  Sigmoid, Slice. All are in `tract-onnx`.

The same Hugging Face repo also has fp16, int8 and q4 files. Only the float32 one is kept:
it is what `tract` runs best on the CPU, and the smaller ones are worth trying only once
R4/R5 in `research.md` has measured the float one.

### Updating it

Download the new revision's `onnx/model.onnx` into this folder under the same name, then
change the revision, size and SHA-256 here and in `src/model.rs` in the same commit.
