# Credits

Niwcast core is a Rust port of parts of **Tinycast** by Abue Ammar
(https://github.com/abue-ammar/tinycast, commit a54689df840d9ed9580267770a9e82f951320203),
Copyright (C) 2026 Abue Ammar, licensed under the GNU Affero General Public License v3.
This port is a modified version made in December 2026 and is under the same licence, see [LICENSE](LICENSE).
Each source file names the Tinycast file it was ported from.

`data/` comes from Tinycast too. Its emoji names and keywords are derived from Unicode and CLDR data,
used under the Unicode License v3 (https://www.unicode.org/license.txt). Currency names come from CLDR.

Time zone data comes from the IANA database through `jiff-tzdb`, and calendar data from Unicode ICU4X
(Unicode License v3). Exchange rates are not part of this crate. When the app downloads them it must
credit the European Central Bank, or CoinGecko for coins.
