# Rekonstrukcija forenzičkih vremenskih linija

Rust CLI alat za rekonstrukciju i poređenje aktivnosti na slikama USB i SD medijuma sa FAT32, exFAT i NTFS fajl-sistemima. Za analizu metapodataka koristi se The Sleuth Kit.

## Integritet dokaza

Slike dokaza se ne čuvaju u Git-u. Analiza ih otvara samo za čitanje, a SHA-256 heš služi za proveru da sadržaj nije promenjen.

## Kali Linux

Iz korena repozitorijuma pokrenuti `bash scripts/kali-check.sh`. Skripta radi iz bilo kog direktorijuma, proverava alate, gradi program i pokreće testove. Dostupne komande su `hash`, `timeline`, `compare` i `diff`.

Tehnologije: Rust, The Sleuth Kit, dd/ewfacquire, SHA-256, FAT32/exFAT/NTFS i Bash.

Licenca: MIT (`LICENSE`); vlasnik potvrđuje licencu pre završne predaje.
