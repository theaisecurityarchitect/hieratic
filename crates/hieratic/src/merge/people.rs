//! Address blocks and greeting lines: a pattern of Word that names the parts
//! of an address, and the columns of a list these parts stand in.

use std::collections::HashMap;

use crate::xml::Element;

/// A part of an address as patterns name it, the name Word gives it when it
/// asks for the column, and what such columns are called in lists.
const PARTS: &[(&str, &str, &[&str])] = &[
    (
        "TITLE",
        "Courtesy Title",
        &[
            "courtesytitle",
            "title",
            "salutation",
            "anrede",
            "civilité",
            "civilite",
            "titre",
            "tratamiento",
            "trattamento",
            "aanhef",
            "titel",
            "titolo",
        ],
    ),
    (
        "FIRST",
        "First Name",
        &[
            "firstname",
            "givenname",
            "first",
            "vorname",
            "prénom",
            "prenom",
            "nombre",
            "nome",
            "voornaam",
        ],
    ),
    (
        "MIDDLE",
        "Middle Name",
        &["middlename", "middle", "zweitervorname", "secondname"],
    ),
    (
        "LAST",
        "Last Name",
        &[
            "lastname",
            "surname",
            "familyname",
            "last",
            "nachname",
            "familienname",
            "nom",
            "nomdefamille",
            "apellido",
            "apellidos",
            "cognome",
            "achternaam",
            "name",
            "fullname",
        ],
    ),
    ("SUFFIX", "Suffix", &["suffix", "namenszusatz", "suffixe"]),
    ("NICK", "Nickname", &["nickname", "spitzname", "rufname"]),
    (
        "JOB",
        "Job Title",
        &["jobtitle", "position", "funktion", "fonction", "cargo"],
    ),
    (
        "COMPANY",
        "Company",
        &[
            "company",
            "companyname",
            "organization",
            "organisation",
            "firma",
            "unternehmen",
            "société",
            "societe",
            "entreprise",
            "empresa",
            "azienda",
            "bedrijf",
        ],
    ),
    (
        "STREET1",
        "Address 1",
        &[
            "address1",
            "addressline1",
            "address",
            "street",
            "streetaddress",
            "adresse",
            "adresse1",
            "anschrift",
            "straße",
            "strasse",
            "rue",
            "calle",
            "dirección",
            "direccion",
            "indirizzo",
            "via",
            "adres",
            "straat",
        ],
    ),
    (
        "STREET2",
        "Address 2",
        &[
            "address2",
            "addressline2",
            "adresse2",
            "adresszusatz",
            "complement",
        ],
    ),
    (
        "CITY",
        "City",
        &[
            "city", "town", "ort", "stadt", "ville", "ciudad", "città", "citta", "plaats",
        ],
    ),
    (
        "STATE",
        "State",
        &["state", "province", "bundesland", "kanton", "provincia"],
    ),
    (
        "POSTAL",
        "Postal Code",
        &[
            "postalcode",
            "postcode",
            "zip",
            "zipcode",
            "plz",
            "postleitzahl",
            "codepostal",
            "códigopostal",
            "codigopostal",
            "cap",
        ],
    ),
    (
        "COUNTRY",
        "Country or Region",
        &[
            "country",
            "countryorregion",
            "land",
            "pays",
            "país",
            "pais",
            "paese",
        ],
    ),
];

/// A name without what lists write differently: case, spaces and signs.
pub(super) fn bare(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Reads which columns the list of the file has for the parts of an address.
pub(crate) fn mapped(settings: &Element, out: &mut HashMap<String, String>) {
    for map in settings.descendants("w:fieldMapData") {
        let says = |name: &str| map.child(name).and_then(|e| e.attr("w:val"));
        if let (Some(name), Some(to)) = (says("w:name"), says("w:mappedName"))
            && says("w:type") != Some("null")
            && out.len() < 200
        {
            out.insert(bare(to), name.to_owned());
        }
    }
}

/// The columns a part of an address may stand in, the best first: what the
/// file says, then the usual names.
pub(super) fn names_of(key: &str, map: &HashMap<String, String>) -> Vec<String> {
    let (key, partner) = match key.strip_suffix('0') {
        Some(front) => (front, false),
        None => match key.strip_suffix('1') {
            Some(front) if front != "STREET" => (front, true),
            _ => (key, false),
        },
    };
    let Some((_, word, usual)) = PARTS.iter().find(|p| p.0 == key) else {
        return Vec::new();
    };
    if partner {
        let own = map.get(&bare(&format!("Spouse {word}"))).cloned();
        let more = usual
            .iter()
            .flat_map(|n| [format!("spouse{n}"), format!("partner{n}"), format!("{n}2")]);
        return own.into_iter().chain(more).collect();
    }
    let own = map.get(&bare(word)).cloned();
    own.into_iter()
        .chain(usual.iter().map(|n| (*n).to_owned()))
        .collect()
}

/// The name Word shows for a part, for `inspect` and for messages.
pub(super) fn shown(key: &str, map: &HashMap<String, String>) -> Option<String> {
    let key = key.strip_suffix('0').unwrap_or(key);
    let (_, word, _) = PARTS.iter().find(|p| p.0 == key)?;
    Some(map.get(&bare(word)).cloned().unwrap_or((*word).to_owned()))
}

/// A piece of the pattern of an address or a greeting.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Piece {
    Text(String),
    /// A part, with what stands around it if it is not empty.
    Part {
        before: String,
        key: String,
        after: String,
    },
}

/// Reads a pattern such as `<<_FIRST0_>><< _LAST0_>>`.
pub(super) fn pattern(text: &str) -> Vec<Piece> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find("<<") {
        if at > 0 {
            out.push(Piece::Text(rest[..at].to_owned()));
        }
        let inner = &rest[at + 2..];
        let Some(end) = inner.find(">>") else {
            rest = &rest[at..];
            break;
        };
        out.push(part(&inner[..end]));
        rest = &inner[end + 2..];
    }
    if !rest.is_empty() {
        out.push(Piece::Text(rest.to_owned()));
    }
    out
}

fn part(inner: &str) -> Piece {
    let mut from = 0;
    while let Some(at) = inner[from..].find('_').map(|i| from + i) {
        let name: String = inner[at + 1..]
            .chars()
            .take_while(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
            .collect();
        let end = at + 1 + name.len();
        if !name.is_empty() && inner[end..].starts_with('_') {
            return Piece::Part {
                before: inner[..at].to_owned(),
                key: name,
                after: inner[end + 1..].to_owned(),
            };
        }
        from = at + 1;
    }
    Piece::Text(inner.to_owned())
}

/// The pattern Word takes where a field names none.
pub(super) const ADDRESS: &str = "<<_TITLE0_ >><<_FIRST0_>><< _LAST0_>><< _SUFFIX0_>>\n<<_COMPANY_\n>><<_STREET1_\n>><<_STREET2_\n>><<_CITY_>><<, _STATE_>><< _POSTAL_>><<\n_COUNTRY_>>";
pub(super) const GREETING: &str = "<<_BEFORE_ Dear >><<_TITLE0_>><< _LAST0_>><<_AFTER_ ,>>";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns_are_read() {
        let part = |before: &str, key: &str, after: &str| Piece::Part {
            before: before.into(),
            key: key.into(),
            after: after.into(),
        };
        assert_eq!(
            pattern("<<_TITLE0_ >>x<< _LAST0_>>\n<<_BEFORE_ Dear >>"),
            [
                part("", "TITLE0", " "),
                Piece::Text("x".into()),
                part(" ", "LAST0", ""),
                Piece::Text("\n".into()),
                part("", "BEFORE", " Dear "),
            ]
        );
        assert_eq!(pattern("<<a_b>><<").len(), 2);
        let map = HashMap::from([("lastname".to_owned(), "Kunde".to_owned())]);
        assert_eq!(names_of("LAST0", &map)[0], "Kunde");
        assert_eq!(names_of("STREET1", &map)[0], "address1");
        assert!(names_of("LAST1", &map).contains(&"partnernachname".to_owned()));
        assert_eq!(shown("CITY", &map).as_deref(), Some("City"));
    }
}
