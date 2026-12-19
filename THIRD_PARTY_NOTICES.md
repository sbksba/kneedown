# Third-party notices

Kneedown is licensed under the AGPL-3.0-or-later (see [LICENSE](LICENSE)). The material below keeps its own license.

| Material | Where | Source | License |
|---|---|---|---|
| Circuit layouts (`*.geojson`) | `circuits/` | [bacinger/f1-circuits](https://github.com/bacinger/f1-circuits), © 2019-2025 Tomislav Bacinger | MIT, full text in [circuits/LICENSE-f1-circuits.md](circuits/LICENSE-f1-circuits.md) |
| Valencia circuit layout (Circuit Ricardo Tormo) | Not shipped: `motogp-ingest tribute` downloads it into the user's database | [OpenStreetMap](https://www.openstreetmap.org/copyright), © OpenStreetMap contributors | [ODbL 1.0](https://opendatacommons.org/licenses/odbl/); the replay shows the attribution under the map |
| Plus Jakarta Sans font | `front/fonts/`, `site/fonts/` | The Plus Jakarta Sans Project Authors | SIL Open Font License 1.1, [front/fonts/OFL-PlusJakartaSans.txt](front/fonts/OFL-PlusJakartaSans.txt) |
| Space Grotesk font | `site/fonts/` | Space Grotesk Project Authors | SIL Open Font License 1.1, [site/fonts/OFL-space-grotesk.txt](site/fonts/OFL-space-grotesk.txt) |
| IBM Plex Sans and IBM Plex Mono fonts | `site/fonts/` | IBM Corp. | SIL Open Font License 1.1, [site/fonts/OFL-ibm-plex.txt](site/fonts/OFL-ibm-plex.txt) |
| JetBrains Mono font | `site/fonts/` | JetBrains Mono Project Authors | SIL Open Font License 1.1, [site/fonts/OFL-jetbrains-mono.txt](site/fonts/OFL-jetbrains-mono.txt) |
| Analysis PDF line formats | `crates/ingest/src/pdf.rs` | Approach ported from [PyMotoGP](https://github.com/tejred213/PyMotoGP), © Tejas Redkar | MIT |

Rust dependencies are fetched by Cargo and keep their own licenses, listed in each crate's metadata (`cargo metadata` or [cargo-about](https://github.com/EmbarkStudios/cargo-about) produce a full report).

MotoGP is a trademark of Dorna Sports S.L. Kneedown is not affiliated with Dorna, MotoGP or any team or rider. Timing data fetched from motogp.com stays subject to its terms of use.

## PyMotoGP license (MIT)

Copyright (c) Tejas Redkar

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
