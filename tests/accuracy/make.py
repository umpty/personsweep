"""Makes the sets that the accuracy is measured on, and the right answers.

Every number is invented here and checked by python-stdnum, which is not made by
the people who made personsweep. Dates of birth are those of people born in 1900
to 1909, and other numbers are of ranges that are not given out where a country
has one.
"""

import calendar
import csv
import io
import json
import random
import string
import sys
import uuid
from pathlib import Path

from stdnum import iban, luhn
from stdnum.at import vnr
from stdnum.be import nn
from stdnum.cz import rc
from stdnum.de import idnr
from stdnum.dk import cpr
from stdnum.es import dni, nie
from stdnum.fi import hetu
from stdnum.fr import nir
from stdnum.ie import pps
from stdnum.it import codicefiscale
from stdnum.nl import bsn
from stdnum.pl import pesel
from stdnum.pt import cc, nif
from stdnum.se import personnummer

DRAW = random.Random(20260501)
VALUES = 500


def digits(count):
    return "".join(DRAW.choice(string.digits) for _ in range(count))


def letters(count):
    return "".join(DRAW.choice(string.ascii_uppercase) for _ in range(count))


def until(make, is_valid):
    while True:
        value = make()
        if is_valid(value):
            return value


def born():
    return f"0{DRAW.randint(0, 9)}", f"{DRAW.randint(1, 12):02}", f"{DRAW.randint(1, 28):02}"


def year_first():
    return "".join(born())


def day_first():
    return "".join(reversed(born()))


def make_iban():
    country, bank = DRAW.choice(
        [
            ("NL", "TEST" + digits(10)),
            ("DE", "99999999" + digits(10)),
            ("BE", "999" + digits(9)),
            ("FR", "99999" + digits(18)),
            ("ES", "9999" + digits(16)),
            ("IT", "X99999" + digits(17)),
            ("PL", "99999999" + digits(16)),
            ("SE", "999" + digits(17)),
        ]
    )
    return country + iban.calc_check_digits(country + "00" + bank) + bank


def make_card():
    start, length = DRAW.choice([("411111", 16), ("555555", 16), ("378282", 15), ("601111", 16), ("353011", 16)])
    number = start + digits(length - 7)
    return number + luhn.calc_check_digit(number)


def make_nir():
    return until(lambda: DRAW.choice("12") + year_first()[:4] + "99" + digits(8), lambda v: nir.is_valid(v) and "000" not in (v[7:10], v[10:13]))


def make_codice():
    return until(
        lambda: letters(3) + letters(3) + "0" + digits(1) + DRAW.choice("ABCDEHLMPRST") + f"{DRAW.randint(1, 28):02}" + "Z" + digits(3) + letters(1),
        codicefiscale.is_valid,
    )


def make_cartao():
    number = "99" + digits(7) + letters(2)
    return number + cc.calc_check_digit(number)


def grouped(value, *sizes, sign=" "):
    parts, at = [], 0
    for size in sizes:
        parts.append(value[at : at + size])
        at += size
    return sign.join([*parts, value[at:]] if at < len(value) else parts)


# The kind, a maker, how people write it, and names of columns that say what it is.
KINDS = {
    "email": (lambda: f"{letters(5).lower()}.{letters(7).lower()}@made-up-mail.eu", [str, str.upper], ["email", "e-mail", "mailadres"]),
    "phone": (
        lambda: "+" + DRAW.choice(["3197", "44790", "3319", "4930", "3490"]) + digits(7),
        [str, lambda v: grouped(v, 3, 2, 3)],
        ["phone", "telefoon", "mobile_number"],
    ),
    "iban": (make_iban, [str, lambda v: " ".join(v[i : i + 4] for i in range(0, len(v), 4))], ["iban", "rekeningnummer", "bank_account"]),
    "card": (make_card, [str, lambda v: grouped(v, 4, 4, 4) if len(v) == 16 else grouped(v, 4, 6)], ["card_number", "creditcard", "pan"]),
    "at-svnr": (lambda: until(lambda: DRAW.choice("123456789") + digits(3) + day_first(), vnr.is_valid), [str, lambda v: grouped(v, 4)], ["svnr", "Sozialversicherungsnummer"]),
    "be-nrn": (
        lambda: until(lambda: year_first() + f"{DRAW.randint(1, 997):03}" + digits(2), nn.is_valid),
        [str, lambda v: f"{v[:2]}.{v[2:4]}.{v[4:6]}-{v[6:9]}.{v[9:]}"],
        ["rijksregisternummer", "niss", "insz"],
    ),
    "cz-rc": (lambda: until(lambda: year_first() + digits(4), rc.is_valid), [str, lambda v: grouped(v, 6, sign="/")], ["rodne_cislo", "rodnecislo"]),
    "de-idnr": (lambda: until(lambda: "99" + digits(9), idnr.is_valid), [str, lambda v: grouped(v, 2, 3, 3)], ["steuer_id", "Steueridentifikationsnummer"]),
    "dk-cpr": (lambda: until(lambda: day_first() + DRAW.choice("0123") + digits(3), cpr.is_valid), [str, lambda v: grouped(v, 6, sign="-")], ["cpr", "cpr_nummer"]),
    "es-dni": (
        lambda: DRAW.choice(
            [
                lambda: (lambda n: n + dni.calc_check_digit(n))("99" + digits(6)),
                lambda: (lambda n: n + nie.calc_check_digit(n))("Z99" + digits(5)),
            ]
        )(),
        [str, str.lower],
        ["dni", "nif", "nie"],
    ),
    "fi-hetu": (lambda: until(lambda: day_first() + "-9" + digits(2) + DRAW.choice("0123456789ABCDEFHJKLMNPRSTUVWXY"), lambda v: hetu.is_valid(v, True)), [str], ["hetu", "henkilotunnus"]),
    "fr-nir": (make_nir, [str, lambda v: grouped(v, 1, 2, 2, 2, 3, 3)], ["nir", "numero_securite_sociale"]),
    "ie-pps": (lambda: until(lambda: "9" + digits(6) + letters(1) + DRAW.choice(["", "A"]), pps.is_valid), [str], ["pps", "ppsn"]),
    "it-cf": (make_codice, [str, str.lower], ["codice_fiscale", "cf"]),
    "nl-bsn": (lambda: until(lambda: "9999" + digits(5), bsn.is_valid), [str, lambda v: grouped(v, 4, 2, sign=".")], ["bsn", "burgerservicenummer"]),
    "pl-pesel": (lambda: until(lambda: year_first() + digits(5), pesel.is_valid), [str], ["pesel", "nr_pesel"]),
    "pt-cc": (make_cartao, [str, lambda v: grouped(v, 8, 1)], ["cartao_cidadao", "cartao_de_cidadao"]),
    "pt-nif": (lambda: until(lambda: "399" + digits(6), nif.is_valid), [str, lambda v: grouped(v, 3, 3)], ["nif", "contribuinte"]),
    "se-pnr": (lambda: until(lambda: year_first() + digits(4), personnummer.is_valid), [str, lambda v: grouped(v, 6, sign="-"), lambda v: "19" + v], ["personnummer", "personal_number"]),
}


def filler(row):
    return [str(row), f"2026-05-{row % 28 + 1:02} 10:{row % 60:02}:00", f"{DRAW.randint(1, 9999)}.{DRAW.randint(0, 99):02}", "Zork Quibble"]


def with_values(root):
    """Files with values of one kind, in the ways that they are kept."""
    truth = {}
    for kind, (make, notations, names) in KINDS.items():
        # Different ones, because the same value again says nothing new.
        values = [notations[at % len(notations)](make()) for at in range(VALUES)]
        plain = [make() for _ in range(VALUES)]
        files = {}
        files["labelled.log"] = "".join(f"2026-05-01T10:00:00Z INFO request done {names[at % len(names)]}={value} status=200\n" for at, value in enumerate(values))
        files["prose.txt"] = "".join(f"Asked by phone about case {at}. {names[at % len(names)]}: {value}. To be called back.\n" for at, value in enumerate(values))
        files["records.jsonl"] = "".join(json.dumps({"id": at, "note": "x", names[at % len(names)]: value, "total": 12.5}) + "\n" for at, value in enumerate(values))
        for name, column, used in [("named.csv", names[0], values), ("unnamed.csv", "field_7", plain)]:
            table = io.StringIO()
            writer = csv.writer(table)
            writer.writerow(["id", "created", "total", "name", column])
            writer.writerows([*filler(at), value] for at, value in enumerate(used))
            files[name] = table.getvalue()
        rows = ",".join("(" + ",".join(f"'{part}'" for part in [*filler(at), value]) + ")" for at, value in enumerate(plain))
        files["dump.sql"] = f"CREATE TABLE `people` (\n  `id` int,\n  `created` datetime,\n  `total` decimal(8,2),\n  `name` text,\n  `extra` varchar(64)\n);\nINSERT INTO `people` VALUES {rows};\n"
        for name, content in files.items():
            path = root / "with" / kind / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(content, encoding="utf-8")
            truth[f"with/{kind}/{name}"] = {kind: VALUES}
    return truth


def without_values(root):
    """Files with a million numbers each that are of nobody."""
    count = 1_000_000
    start = DRAW.randint(200_000_000, 300_000_000)

    def ean():
        number = "87" + digits(10)
        return number + str(-sum(int(d) * (3 if at % 2 else 1) for at, d in enumerate(number)) % 10)

    def imei():
        number = "35" + digits(12)
        return number + luhn.calc_check_digit(number)

    organizations = [value for value in map(str, range(850_000_000, 861_000_100)) if bsn.is_valid(value)]

    sets = {
        "orders of 9 digits, counting up": lambda at: str(start + at),
        "customers of 8 digits, counting up": lambda at: str(10_000_000 + at),
        "random numbers of 9 digits": lambda _: digits(9),
        "random numbers of 10 digits": lambda _: digits(10),
        "random numbers of 11 digits": lambda _: digits(11),
        "random numbers of 12 digits": lambda _: digits(12),
        "random numbers of 15 digits": lambda _: digits(15),
        "random numbers of 16 digits": lambda _: digits(16),
        "seconds since 1970": lambda at: str(1_700_000_000 + at * 37),
        "milliseconds since 1970": lambda at: str(1_700_000_000_000 + at * 37_123),
        "orders by date, as 260501-0042": lambda at: f"26{at // 40_000 % 12 + 1:02}{at // 2000 % 28 + 1:02}-{at % 10_000:04}",
        "times as 20260501103000": lambda at: f"2026{at // 40_000 % 12 + 1:02}{at // 2000 % 28 + 1:02}{at % 24:02}{at % 60:02}{at % 59:02}",
        "barcodes of 13 digits": lambda _: ean(),
        "IMEI of phones": lambda _: imei(),
        "UUID": lambda _: str(uuid.UUID(int=DRAW.getrandbits(128))),
        "sessions of 16 hexadecimal digits": lambda _: f"{DRAW.getrandbits(64):016x}",
        "sessions of 32 letters and digits": lambda _: "".join(DRAW.choices(string.ascii_letters + string.digits, k=32)),
        "codes of 12 letters and digits": lambda _: "".join(DRAW.choices(string.ascii_uppercase + string.digits, k=12)),
        "codes of 9 letters and digits": lambda _: "".join(DRAW.choices(string.ascii_uppercase + string.digits, k=9)),
        "sums of 40 hexadecimal digits": lambda _: f"{DRAW.getrandbits(160):040x}",
        "part numbers as 4711-0815-A2": lambda _: f"{digits(4)}-{digits(4)}-{letters(1)}{digits(1)}",
        "amounts": lambda _: f"{digits(7)}.{digits(2)}",
        "places on earth": lambda _: f"{DRAW.randint(-89, 89)}.{digits(7)} {DRAW.randint(-179, 179)}.{digits(7)}",
        "places on earth with a plus": lambda _: f"+{DRAW.randint(0, 179)}.{digits(DRAW.randint(6, 8))}",
        "differences of 10 digits with a plus": lambda _: f"+{DRAW.randint(1, 9)}{digits(9)}",
        "differences of 11 digits with a plus": lambda _: f"+{DRAW.randint(1, 9)}{digits(10)}",
        "RSIN of organizations": lambda at: organizations[at],
        "orders by date, as 260501-123-45": lambda at: f"26{at // 40_000 % 12 + 1:02}{at // 2000 % 28 + 1:02}-{digits(3)}-{digits(2)}",
        "messages, as msgid=<...@mail.shop.nl>": lambda at: f"msgid=<{DRAW.getrandbits(32):08x}.{at}@mail.made-up-shop.nl>",
        "messages, as <...@mail.shop.nl>": lambda at: f"<2026050110{at % 60:02}{at % 59:02}.{digits(6)}.{letters(4)}@mail.made-up-shop.nl>",
        "addresses of machines": lambda _: ".".join(str(DRAW.randint(1, 254)) for _ in range(4)) + f":{DRAW.randint(1024, 65535)}",
    }
    truth = {}
    for at, (name, make) in enumerate(sets.items()):
        for form in ["log", "csv"]:
            path = root / "without" / f"{at:02}.{form}"
            path.parent.mkdir(parents=True, exist_ok=True)
            with path.open("w", encoding="utf-8") as file:
                if form == "csv":
                    file.write("nr,field_7,amount\n")
                for row in range(count):
                    value = make(row)
                    if form == "csv":
                        file.write(f"{row},{value},{row % 977}\n")
                    else:
                        file.write(f"2026-05-01T10:00:00Z INFO handled {value} in {row % 977} ms\n")
            truth[f"without/{at:02}.{form}"] = {"name": f"{name}, in a {'table' if form == 'csv' else 'log'}", "count": count}
    return truth


def compared(root):
    """Random numbers in the form of each kind. How many are valid is the answer of
    python-stdnum, for each file of a thousand."""
    forms = {
        "at-svnr": (lambda: digits(10), lambda v: vnr.is_valid(v) and austrian(v), "svnr"),
        "be-nrn": (lambda: f"{DRAW.choice([*range(26), *range(41, 100)]):02}" + DRAW.choice("01") + digits(8), lambda v: nn.is_valid(v) and v[6:9] != "000" and belgian(v), "rijksregisternummer"),
        "cz-rc": (lambda: digits(2) + DRAW.choice("012567") + digits(7), lambda v: rc.is_valid(v), "rodne_cislo"),
        "de-idnr": (lambda: digits(11), idnr.is_valid, "steuer_id"),
        "es-dni": (lambda: digits(8) + letters(1), dni.is_valid, "dni"),
        "fi-hetu": (lambda: f"{DRAW.randint(1, 31):02}{DRAW.randint(1, 12):02}{digits(2)}{DRAW.choice('+-ABCDEFYXWVU')}{digits(3)}{DRAW.choice(string.digits + string.ascii_uppercase)}", lambda v: hetu.is_valid(v, True), "hetu"),
        "fr-nir": (lambda: DRAW.choice("12") + digits(2) + f"{DRAW.randint(1, 12):02}" + digits(10), lambda v: nir.is_valid(v) and "000" not in (v[7:10], v[10:13]) and v[5:7] != "00", "nir"),
        "ie-pps": (lambda: digits(7) + letters(1) + DRAW.choice(["", "A", "B", "H", "W", "T", "X"]), pps.is_valid, "ppsn"),
        "it-cf": (lambda: letters(6) + digits(2) + DRAW.choice("ABCDEHLMPRST") + digits(2) + letters(1) + digits(3) + letters(1), lambda v: codicefiscale.is_valid(v) and 0 < int(v[9:11]) % 40 < 32 and int(v[9:11]) < 72, "codice_fiscale"),
        "nl-bsn": (lambda: digits(9), lambda v: bsn.is_valid(v) and not v.startswith("00"), "bsn"),
        "pl-pesel": (lambda: digits(2) + DRAW.choice("0123456789") + digits(8), pesel.is_valid, "pesel"),
        "pt-nif": (lambda: DRAW.choice("123") + digits(8), nif.is_valid, "contribuinte"),
        "se-pnr": (lambda: digits(2) + DRAW.choice("01") + digits(1) + DRAW.choice("0123") + digits(5), lambda v: personnummer.is_valid(v) and v[6:9] != "000", "personnummer"),
        "card": (lambda: "4" + digits(15), luhn.is_valid, "card_number"),
        "iban": (lambda: "NL" + digits(2) + letters(4) + digits(10), iban.is_valid, "iban"),
    }
    truth = {}
    for kind, (make, is_valid, name) in forms.items():
        for part in range(1000):
            values = [make() for _ in range(1000)]
            path = root / "compared" / kind / f"{part:03}.csv"
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(f"id,{name}\n" + "".join(f"{at},{value}\n" for at, value in enumerate(values)), encoding="utf-8")
            truth[f"compared/{kind}/{part:03}.csv"] = {kind: sum(map(is_valid, values))}
    return truth


def is_day(year, month, day):
    """Whether there is such a day, in a century that is not known."""
    if month == 2 and year % 4 == 0:
        return 1 <= day <= 29
    return 1 <= day <= calendar.monthrange(2001, month)[1]


def austrian(value):
    """python-stdnum does not look at the date. The month goes on up to 15 when the
    numbers of a day ran out."""
    day, month, year = int(value[4:6]), int(value[6:8]), int(value[8:])
    return 13 <= month <= 15 and 1 <= day <= 31 or 1 <= month <= 12 and is_day(year, month, day)


def belgian(value):
    """python-stdnum takes days that a month does not have for unknown ones."""
    year, month, day = int(value[:2]), int(value[2:4]), int(value[4:6])
    return day <= 31 if month == 0 or day == 0 else is_day(year, month, day)


def main():
    root = Path(sys.argv[1])
    truth = {"with": with_values(root), "without": without_values(root)}
    if "--compared" in sys.argv:
        truth["compared"] = compared(root)
    (root / "truth.json").write_text(json.dumps(truth), encoding="utf-8")


main()
