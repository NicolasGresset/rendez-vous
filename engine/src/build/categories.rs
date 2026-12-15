//! The category of an OpenStreetMap feature: which ones are places, and the label shown for each
//! (UI text, hence in French: the page's address search shows and searches it).
//!
//! The category is the first of these tags that is kept, written `key=value` (`amenity=bar`,
//! `shop=bakery`, `office=company`…): `amenity`, only the values listed below (benches, lockers and
//! chargers are not looked for by name); `office`, `shop` and `craft`, any value but `shop=vacant`.

/// The keys in the order tried, and the label of a value not listed.
const KEYS: [(&str, Option<&str>); 4] = [
    ("amenity", None),
    ("office", Some("bureau")),
    ("shop", Some("commerce")),
    ("craft", Some("artisan")),
];

const VACANT: &str = "shop=vacant";

/// The category and its label of a feature whose tags `value_of` gives, `None` if it is not a place.
pub fn of_tags<'a>(value_of: impl Fn(&str) -> Option<&'a str>) -> Option<(String, &'static str)> {
    KEYS.iter().find_map(|&(key, default)| {
        let code = format!("{key}={}", value_of(key)?);
        if code == VACANT {
            return None;
        }
        let listed = LABELS.iter().find(|(listed, _)| *listed == code);
        let label = listed.map(|&(_, label)| label).or(default)?;
        Some((code, label))
    })
}

#[rustfmt::skip]
const LABELS: &[(&str, &str)] = &[
    ("amenity=bar", "bar"),
    ("amenity=restaurant", "restaurant"),
    ("amenity=school", "école"),
    ("amenity=fast_food", "restauration rapide"),
    ("amenity=parking", "parking"),
    ("amenity=bank", "banque"),
    ("amenity=pharmacy", "pharmacie"),
    ("amenity=place_of_worship", "lieu de culte"),
    ("amenity=doctors", "médecin"),
    ("amenity=cafe", "café"),
    ("amenity=community_centre", "salle municipale"),
    ("amenity=kindergarten", "crèche"),
    ("amenity=university", "université"),
    ("amenity=post_office", "bureau de poste"),
    ("amenity=dentist", "dentiste"),
    ("amenity=townhall", "mairie"),
    ("amenity=college", "collège, lycée"),
    ("amenity=marketplace", "marché"),
    ("amenity=library", "bibliothèque"),
    ("amenity=driving_school", "auto-école"),
    ("amenity=theatre", "théâtre"),
    ("amenity=veterinary", "vétérinaire"),
    ("amenity=pub", "pub"),
    ("amenity=police", "police"),
    ("amenity=nightclub", "boîte de nuit"),
    ("amenity=arts_centre", "centre culturel"),
    ("amenity=clinic", "clinique"),
    ("amenity=hospital", "hôpital"),
    ("amenity=cinema", "cinéma"),
    ("amenity=music_school", "école de musique"),
    ("amenity=social_centre", "centre social"),
    ("amenity=ice_cream", "glacier"),
    ("amenity=research_institute", "institut de recherche"),
    ("amenity=childcare", "garde d'enfants"),
    ("amenity=dojo", "dojo"),
    ("amenity=toy_library", "ludothèque"),
    ("amenity=fire_station", "pompiers"),
    ("amenity=biergarten", "biergarten"),
    ("amenity=events_venue", "salle d'événements"),
    ("amenity=bus_station", "gare routière"),
    ("amenity=courthouse", "tribunal"),
    ("amenity=dancing_school", "école de danse"),
    ("amenity=language_school", "école de langues"),
    ("amenity=coworking_space", "coworking"),
    ("amenity=social_facility", "établissement social"),
    ("amenity=food_court", "aire de restauration"),
    ("office=company", "entreprise"),
    ("office=estate_agent", "agence immobilière"),
    ("office=insurance", "assurance"),
    ("office=association", "association"),
    ("office=government", "administration"),
    ("office=employment_agency", "agence pour l'emploi"),
    ("office=it", "informatique"),
    ("office=architect", "architecte"),
    ("office=accountant", "comptable"),
    ("office=notary", "notaire"),
    ("office=educational_institution", "enseignement"),
    ("office=lawyer", "avocat"),
    ("office=research", "recherche"),
    ("office=financial", "finance"),
    ("office=coworking", "coworking"),
    ("office=advertising_agency", "agence de publicité"),
    ("office=engineer", "ingénierie"),
    ("office=property_management", "gestion immobilière"),
    ("office=consulting", "conseil"),
    ("office=ngo", "ONG"),
    ("office=geodesist", "géomètre"),
    ("office=union", "syndicat"),
    ("office=diplomatic", "consulat"),
    ("office=construction_company", "BTP"),
    ("office=travel_agent", "agence de voyage"),
    ("office=political_party", "parti politique"),
    ("shop=clothes", "vêtements"),
    ("shop=hairdresser", "coiffeur"),
    ("shop=bakery", "boulangerie"),
    ("shop=convenience", "supérette"),
    ("shop=beauty", "institut de beauté"),
    ("shop=car_repair", "garage"),
    ("shop=optician", "opticien"),
    ("shop=supermarket", "supermarché"),
    ("shop=butcher", "boucherie"),
    ("shop=jewelry", "bijouterie"),
    ("shop=car", "concession auto"),
    ("shop=laundry", "laverie"),
    ("shop=shoes", "chaussures"),
    ("shop=florist", "fleuriste"),
    ("shop=newsagent", "presse"),
    ("shop=books", "librairie"),
    ("shop=doityourself", "bricolage"),
    ("shop=furniture", "meubles"),
    ("shop=bicycle", "vélos"),
    ("shop=deli", "épicerie fine"),
    ("shop=greengrocer", "primeur"),
    ("shop=pastry", "pâtisserie"),
    ("shop=cosmetics", "cosmétiques"),
    ("shop=interior_decoration", "décoration"),
    ("shop=alcohol", "cave"),
    ("shop=wine", "cave"),
    ("shop=hearing_aids", "audioprothésiste"),
    ("shop=mobile_phone", "téléphonie"),
    ("shop=tobacco", "tabac"),
    ("shop=variety_store", "bazar"),
    ("shop=e-cigarette", "cigarette électronique"),
    ("shop=travel_agency", "agence de voyage"),
    ("shop=tattoo", "tatouage"),
    ("shop=sports", "sport"),
    ("shop=kitchen", "cuisines"),
    ("shop=dry_cleaning", "pressing"),
    ("shop=gift", "cadeaux"),
    ("shop=cheese", "fromagerie"),
    ("shop=chocolate", "chocolatier"),
    ("shop=frozen_food", "surgelés"),
    ("shop=motorcycle", "motos"),
    ("shop=massage", "massage"),
    ("shop=electronics", "électronique"),
    ("shop=garden_centre", "jardinerie"),
    ("shop=seafood", "poissonnerie"),
    ("shop=art", "galerie d'art"),
    ("shop=funeral_directors", "pompes funèbres"),
    ("shop=pet", "animalerie"),
    ("shop=mall", "centre commercial"),
    ("shop=computer", "informatique"),
    ("shop=toys", "jouets"),
    ("shop=second_hand", "occasion"),
    ("shop=copyshop", "reprographie"),
    ("shop=confectionery", "confiserie"),
    ("shop=stationery", "papeterie"),
    ("shop=perfumery", "parfumerie"),
    ("shop=chemist", "droguerie"),
    ("shop=antiques", "antiquités"),
    ("shop=hardware", "quincaillerie"),
    ("shop=tea", "thé"),
    ("shop=coffee", "café"),
    ("shop=musical_instrument", "instruments de musique"),
    ("shop=games", "jeux"),
    ("shop=video_games", "jeux vidéo"),
    ("shop=farm", "produits de la ferme"),
    ("shop=locksmith", "serrurier"),
    ("shop=photo", "photo"),
    ("shop=tailor", "retouches"),
    ("shop=music", "disquaire"),
    ("shop=grocery", "épicerie"),
    ("shop=general", "épicerie"),
    ("shop=kiosk", "kiosque"),
    ("shop=convenience;gas", "station-service"),
    ("shop=gas", "gaz"),
    ("shop=ticket", "billetterie"),
    ("craft=electronics_repair", "réparation"),
    ("craft=shoemaker", "cordonnier"),
    ("craft=dressmaker", "couturier"),
    ("craft=caterer", "traiteur"),
    ("craft=electrician", "électricien"),
    ("craft=cleaning", "nettoyage"),
    ("craft=photographer", "photographe"),
    ("craft=carpenter", "menuisier"),
    ("craft=joiner", "menuisier"),
    ("craft=hvac", "chauffagiste"),
    ("craft=builder", "maçon"),
    ("craft=upholsterer", "tapissier"),
    ("craft=brewery", "brasserie artisanale"),
    ("craft=roofer", "couvreur"),
    ("craft=plumber", "plombier"),
    ("craft=tailor", "tailleur"),
    ("craft=painter", "peintre"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_tag_kept_gives_the_category() {
        let category = |tags: &[(&str, &'static str)]| {
            of_tags(|key| tags.iter().find(|t| t.0 == key).map(|t| t.1))
        };
        let of = |code: &str, label| Some((code.to_string(), label));
        assert_eq!(
            category(&[("shop", "books"), ("amenity", "cafe")]),
            of("amenity=cafe", "café")
        );
        assert_eq!(
            category(&[("amenity", "bench"), ("shop", "books")]),
            of("shop=books", "librairie")
        );
        assert_eq!(
            category(&[("craft", "unheard of")]),
            of("craft=unheard of", "artisan")
        );
        assert_eq!(
            category(&[("shop", "vacant"), ("craft", "tailor")]),
            of("craft=tailor", "tailleur")
        );
        assert_eq!(category(&[("amenity", "bench")]), None);
        assert_eq!(category(&[("shop", "vacant")]), None);
        assert_eq!(category(&[]), None);
    }
}
