# Rekonstrukcija forenzičkih vremenskih linija

Rust CLI alat za rekonstrukciju i poređenje aktivnosti na slikama USB i SD medijuma sa FAT32, exFAT i NTFS fajl-sistemima. Za analizu metapodataka koristi se The Sleuth Kit.

## Integritet dokaza

Slike dokaza se ne čuvaju u Git-u. Analiza ih otvara samo za čitanje, a SHA-256 heš služi za proveru da sadržaj nije promenjen.

## Kali Linux

Pokrenuti `bash scripts/kali-check.sh` iz korena repozitorijuma ili navesti putanju do skripte iz drugog direktorijuma. Skripta proverava alate, gradi program i pokreće testove.

Komanda `hash` računa SHA-256 heš slike i prihvata `--check` za proveru prema sačuvanom hešu. Komande `timeline`, `compare` i `diff` su planirane.

Tehnologije: Rust, The Sleuth Kit, dd/ewfacquire, SHA-256, FAT32/exFAT/NTFS i Bash.

Licenca: MIT (`LICENSE`); vlasnik potvrđuje licencu pre završne predaje.
