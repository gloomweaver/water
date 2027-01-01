#!/bin/sh
# Blood can't put a file into a program, so this writes the tables of the other two programs as constants. Run it before `blood build`.
set -eu
cd "$(dirname "$0")"
constant() { # namespace, name, file
    printf '// Made by `tables.sh` from `%s`\nnamespace %s\n\nconst %s: str = "' "$3" "$1" "$2"
    LC_ALL=C sed -e 's/\\/\\\\/g' -e 's/"/\\"/g' -e 's/[$]/$$/g' -e "s/$(printf '\001')/\\\\x01/g" "$3"
    printf '"\n'
}
constant regex_sets TABLES ../ripgrep_watered/data/tables.txt > src/made_sets.blood
constant types DEFAULT ../wgrep/src/types.txt > src/made_types.blood
constant encodings TABLES ../wgrep/src/encodings.txt > src/made_encodings.blood
