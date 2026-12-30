# Notices

Niwcast is free software under the GNU Affero General Public License, version 3 (see [LICENSE](LICENSE)).

## Tinycast

Parts of Niwcast are ported to Rust and JavaScript from [Tinycast](https://github.com/abue-ammar/tinycast)
(reference commit `a54689df840d9ed9580267770a9e82f951320203`), Copyright (C) 2026 Abue Ammar, licensed under the
GNU Affero General Public License v3 or later. Each ported file names its source at the top.
Niwcast is a separate, modified work. It is not made or endorsed by the Tinycast authors.

Other data notices sit beside the data, such as `crates/core/data/NOTICE.txt`.

## Inter

The interface uses the Inter typeface, copyright the Inter Project Authors, under the SIL Open Font License 1.1. See `ui/fonts/LICENSE.txt`.

## Open English WordNet

The dictionary is made from Open English WordNet, under CC BY 4.0 and the WordNet licence. See `crates/notes-snippets/data/NOTICE.txt`.

## CodeMirror

The notes editor uses CodeMirror 6, under the MIT licence. See `ui/features/notes-snippets/vendor/LICENSE-codemirror.txt`.

## Cities, maps and weather

City names and time zones come from GeoNames, under CC BY 4.0, and land outlines from Natural Earth. Forecasts come from MET Norway, under CC BY 4.0. See `crates/calendar-widgets/data/NOTICE.txt`.

## Extensions

`crates/extensions` ports Tinycast's JavaScript extension runtime from the last commit that had it, the parent of `c5328552`. It also contains:

- **React**, **react-reconciler** and **scheduler**, MIT, Copyright (c) Meta Platforms, Inc. and affiliates.
- Drawings from **Lucide**, ISC, Copyright (c) 2026 Lucide Icons and Contributors; some derive from Feather, MIT, Copyright (c) 2013-present Cole Bemis.
- Names and descriptions from https://github.com/raycast/extensions, MIT, each by its own author.
- **QuickJS-ng**, MIT. **SQLite** is in the public domain.

See [crates/extensions/NOTICE.md](crates/extensions/NOTICE.md). Niwcast is not made by or connected to Raycast or Tinycast.

## Dictation

- **sherpa-onnx**, Apache-2.0, Copyright (c) the k2-fsa authors, and **ONNX Runtime**, MIT, Copyright (c) Microsoft Corporation. Their libraries are next to the program.
- Speech models are not part of Niwcast. The person downloads them: **Parakeet Redux** and **Ultra** by Moondream, based on NVIDIA Parakeet TDT 0.6B v3, CC BY 4.0, and **Qwen3-ASR** by Alibaba, Apache-2.0.
