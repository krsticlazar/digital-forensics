# Rekonstrukcija forenzičkih vremenskih linija

Rust CLI alat za rekonstrukciju i poređenje aktivnosti na slikama USB i SD medijuma sa FAT32, exFAT i NTFS fajl-sistemima. Za analizu metapodataka koristi se The Sleuth Kit.

## Integritet dokaza

Slike dokaza se ne čuvaju u Git-u. Analiza ih otvara samo za čitanje, a SHA-256 heš služi za proveru da sadržaj nije promenjen.

## Kali Linux

Pokrenuti `bash scripts/kali-check.sh` iz korena repozitorijuma ili navesti putanju do skripte iz drugog direktorijuma. Skripta proverava alate, gradi program i pokreće testove.

Skripte u `scripts/`:

- `kali-check.sh`: provera alata, `cargo build` i `cargo test`.
- `owner-check.sh`: cela provera na sintetičkim slikama jednom komandom (traži `sudo`).
- `lab-image.sh`: pravi FAT32, exFAT ili NTFS laboratorijsku sliku i na njoj pokreće scenario.
- `scenario.sh`: izvodi operacije nad fajlovima i beleži ground truth.
- `acquire.sh`: forenzička akvizicija blok uređaja u RAW (opciono i E01) sa SHA-256 proverom.
- `crosscheck.sh`: montira sliku samo za čitanje i ispisuje vremena koja vidi Linux drajver.
- `capture-fixtures.sh`: snima izlaze TSK alata sa slike za testove.
- `owner-sd-import.sh`: uvoz SD kartice iz Windows sesije (akvizicija, `timeline`, `compare`, `diff`).

## Upotreba

Sve komande su podkomande programa `dftimeline`. Izlazni direktorijum se pravi, a postojeći fajlovi se nikad ne prepisuju.

```
dftimeline hash image.dd --check image.sha256
dftimeline timeline image.dd --out out/fat32 [--offset SEKTORI]
dftimeline compare out/fat32/timeline.csv groundtruth.csv --out out/fat32-compare
dftimeline diff out/fat32/timeline.csv out/exfat/timeline.csv --out out/diff
```

- `hash` računa SHA-256 slike; sa `--check` poredi sa sačuvanim hešom.
- `timeline` čita sliku samo za čitanje (TSK), pa piše `timeline.csv`, `body.txt` i `hash.txt` (heš pre i posle, `result=MATCH` ili `MISMATCH`).
- `compare` poredi `timeline.csv` sa ground truth fajlom i piše `report.csv` i `report.md`.
- `diff` poredi dve vremenske linije (npr. FAT32 i exFAT) i piše `report.csv`, `report.md` i `diff.csv`.

`report.csv` i `report.md` sadrže klasu svakog reda (`compare`: `match`, `coarse`, `differs`, `missing`; `diff`: `same`, `changed`, `only_a`, `only_b`), tabelu rezolucija vremena po fajl-sistemu i blok sa hešom slike (`hash.txt`). Prihvatljiv prozor za `compare` je `(t_start - r, t_end]`, gde je `r` rezolucija polja. Redovi za `delete` proveravaju samo da obrisan unos postoji, ne i vreme. FAT i exFAT vremena ispisuju se sa oznakom `Z`, ali uz pretpostavku `TZ=UTC`: stvarni UTC pomak nije poznat.

`compare` čita `hash.txt` pored `timeline.csv`. Ako je `result=MISMATCH`, izveštaj se ipak upiše, ispiše se upozorenje i izlazni kod je 1. Ako `hash.txt` ne postoji, ispisuje se upozorenje `no hash.txt next to the timeline, integrity not shown`, a izlazni kod se ne menja.

Izlazni kodovi: 0 uspeh; 1 heš slike se promenio (`hash --check`, `timeline`, `compare`); 2 pogrešan ulaz ili izlazna putanja; 3 ostale greške (za `timeline` i neuspeli `istat` pozivi).

Poznata ograničenja TSK alata i način kompenzacije opisani su u `docs/tsk-limitations.md`. Primeri izlaza su u `docs/examples/`.

Tehnologije: Rust, The Sleuth Kit, dd/ewfacquire, SHA-256, FAT32/exFAT/NTFS i Bash.

Licenca: MIT (`LICENSE`); vlasnik potvrđuje licencu pre završne predaje.
