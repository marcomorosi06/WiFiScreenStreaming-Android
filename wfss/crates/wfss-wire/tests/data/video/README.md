# Fixtures of `tests/video.rs`

SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

Five short streams of real encoders, split into WFSS frames as T sends them
(sections 24.5 and 24.6 of the specification): a keyframe is the
descriptor of 6 bytes, the parameter sets each after `00 00 00 01`, then
the access unit; any other frame is the access unit. SEI and access unit
delimiters are removed, as T does.

Each file holds, for each frame in order, one byte (`k` keyframe, `d`
droppable, `n` other), the length of the frame as u32 big endian, the
frame.

| File | Encoder and settings | CONFIG |
| --- | --- | --- |
| `x264_cb_64x64.bin` | libx264, profile baseline (Constrained Baseline), keyint 6, no B-frames | H.264 64 x 64, 30 fps |
| `x264_high_64x64_b_slices_cqm.bin` | libx264, profile high, keyint 6, 2 B-frames (not references: droppable), 2 slices, cqm jvt | H.264 64 x 64, 30 fps |
| `x264_main_96x72.bin` | libx264, profile main, keyint 6 (72 lines: coded 80, cropped) | H.264 96 x 72, 30 fps |
| `x265_main_64x64_b_slices.bin` | libx265, profile main, keyint 6 (open GOP: CRA), 2 B-frames, slices 2 | H.265 64 x 64, 30 fps |
| `x265_main_100x70.bin` | libx265, profile main, keyint 6 (coded 104 x 72, conformance window) | H.265 100 x 70, 30 fps |

Made with ffmpeg 6.1.1 (Ubuntu 6.1.1-3ubuntu5) and its libx264 and
libx265, from a test pattern written for this project (bars and gradients
computed in Python), never from third-party images. The encoders are not
part of this project or of its builds; these files are their output on the
project's own pattern, data under the project license, like every file
here. Every field that the core reads was also read with
`ffmpeg -bsf:v trace_headers`, in 57 streams and 652 frames, and found
equal.
