//! The kinds of personal data that are looked for.

use std::fmt;

macro_rules! kinds {
    ($($kind:ident $id:literal $title:literal $many:literal;)*) => {
        /// One kind of personal data.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub(crate) enum Kind { $($kind),* }

        impl Kind {
            pub(crate) const ALL: &'static [Self] = &[$(Self::$kind),*];

            /// The name in options, JSON and the file with accepted findings.
            pub(crate) fn id(self) -> &'static str {
                match self { $(Self::$kind => $id),* }
            }

            /// The name for people.
            pub(crate) fn title(self) -> &'static str {
                match self { $(Self::$kind => $title),* }
            }

            /// The name for people, of more than one.
            pub(crate) fn titles(self) -> &'static str {
                match self { $(Self::$kind => $many),* }
            }
        }
    };
}

kinds! {
    Email "email" "mail address" "mail addresses";
    Phone "phone" "phone number" "phone numbers";
    Iban "iban" "IBAN" "IBANs";
    Card "card" "payment card number" "payment card numbers";
    AtSvnr "at-svnr" "Austrian social security number" "Austrian social security numbers";
    BeNrn "be-nrn" "Belgian national number" "Belgian national numbers";
    CzRc "cz-rc" "Czech or Slovak birth number" "Czech or Slovak birth numbers";
    DeIdnr "de-idnr" "German tax number" "German tax numbers";
    DkCpr "dk-cpr" "Danish CPR number" "Danish CPR numbers";
    EsDni "es-dni" "Spanish DNI or NIE" "Spanish DNIs or NIEs";
    FiHetu "fi-hetu" "Finnish identity code" "Finnish identity codes";
    FrNir "fr-nir" "French social security number" "French social security numbers";
    IePps "ie-pps" "Irish PPS number" "Irish PPS numbers";
    ItCf "it-cf" "Italian tax code" "Italian tax codes";
    NlBsn "nl-bsn" "Dutch BSN" "Dutch BSNs";
    PlPesel "pl-pesel" "Polish PESEL" "Polish PESELs";
    PtCc "pt-cc" "Portuguese card number" "Portuguese card numbers";
    PtNif "pt-nif" "Portuguese NIF" "Portuguese NIFs";
    SePnr "se-pnr" "Swedish personal number" "Swedish personal numbers";
}

impl fmt::Display for Kind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.title())
    }
}

/// A set of kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Kinds(u32);

impl Kinds {
    pub(crate) const NONE: Self = Self(0);
    /// The numbers that a country gives to a person.
    pub(crate) const NATIONAL: Self = Self(Self::all().0 & !0b1111);

    pub(crate) const fn all() -> Self {
        Self((1 << Kind::ALL.len()) - 1)
    }

    pub(crate) const fn only(kind: Kind) -> Self {
        Self(1 << kind as u32)
    }

    #[must_use]
    pub(crate) const fn with(self, kind: Kind) -> Self {
        Self(self.0 | 1 << kind as u32)
    }

    #[must_use]
    pub(crate) const fn without(self, others: Self) -> Self {
        Self(self.0 & !others.0)
    }

    #[must_use]
    pub(crate) const fn and(self, others: Self) -> Self {
        Self(self.0 & others.0)
    }

    #[must_use]
    pub(crate) const fn or(self, others: Self) -> Self {
        Self(self.0 | others.0)
    }

    pub(crate) const fn has(self, kind: Kind) -> bool {
        self.0 & (1 << kind as u32) != 0
    }

    pub(crate) const fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub(crate) fn iter(self) -> impl Iterator<Item = Kind> {
        let mut rest = self.0;
        std::iter::from_fn(move || {
            let at = rest.trailing_zeros() as usize;
            rest &= rest.wrapping_sub(1);
            Kind::ALL.get(at).copied()
        })
    }
}

impl FromIterator<Kind> for Kinds {
    fn from_iter<I: IntoIterator<Item = Kind>>(kinds: I) -> Self {
        kinds.into_iter().fold(Self::NONE, Self::with)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_national_numbers_are_all_but_the_first_four() {
        let others: Vec<Kind> = Kinds::all().without(Kinds::NATIONAL).iter().collect();
        assert_eq!(others, [Kind::Email, Kind::Phone, Kind::Iban, Kind::Card]);
        assert_eq!(Kinds::NATIONAL.iter().count(), 15);
    }

    #[test]
    fn a_set_holds_what_was_put_in() {
        let set: Kinds = [Kind::Iban, Kind::SePnr].into_iter().collect();
        assert!(set.has(Kind::Iban) && set.has(Kind::SePnr) && !set.has(Kind::Card));
        assert!(set.without(set).is_empty());
        assert_eq!(set.and(Kinds::only(Kind::Iban)), Kinds::only(Kind::Iban));
    }
}
