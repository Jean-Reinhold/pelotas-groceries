//! What the fake stores sell: the same products everywhere, with the names and the prices of each store.
//!
//! Stok Center is cheap for dry goods and Nicolini for fresh ones, so a normal list costs least when both get a part.

use groceries::{product::StoreId, text::fold};

/// The name in the tests, the picture, the barcode, and the department. The last three look like the right product and
/// cost less, so they catch whoever takes the cheapest hit.
const GOODS: [(&str, &str, Option<&str>, &str); 11] = [
    ("milk", "milk", Some("7890100000016"), "Laticínios"),
    ("rice", "rice", Some("7890100000023"), "Mercearia"),
    ("coffee", "coffee", Some("7890100000030"), "Mercearia"),
    ("beans", "beans", Some("7890100000047"), "Mercearia"),
    ("paper", "paper", Some("7890100000054"), "Higiene"),
    ("bananas", "bananas", None, "Hortifruti"),
    ("water", "water", Some("7890100000061"), "Bebidas"),
    ("candy", "candy", Some("7890100000078"), "Mercearia"),
    ("skimmed", "milk", Some("7890100000085"), "Laticínios"),
    ("small-rice", "rice", Some("7890100000092"), "Mercearia"),
    ("thin-paper", "paper", Some("7890100000108"), "Higiene"),
];

/// In centavos, in the order of the goods. Bananas cost this per kilogram, and per pack of 500 g at Stok Center.
fn prices(store: StoreId) -> [i64; 11] {
    match store {
        StoreId::Treichel => [479, 2290, 3290, 649, 1790, 599, 189, 549, 439, 529, 599],
        StoreId::GuanabaraDomPedro => [499, 2490, 3390, 699, 1890, 549, 179, 579, 419, 549, 629],
        StoreId::GuanabaraDAlmeida => [489, 2390, 3390, 699, 1890, 579, 179, 569, 449, 529, 619],
        StoreId::GbMix => [469, 2190, 3150, 619, 1690, 598, 175, 529, 429, 499, 569],
        StoreId::Nicolini => [439, 2690, 3590, 799, 2190, 499, 169, 599, 399, 589, 649],
        StoreId::Peruzzo => [499, 2390, 3490, 679, 1990, 549, 199, 589, 459, 539, 629],
        StoreId::StokCenter => [529, 1990, 3190, 579, 1590, 349, 219, 499, 489, 479, 549],
    }
}

fn names(store: StoreId) -> [&'static str; 11] {
    match store {
        StoreId::Treichel => [
            "Leite Uht Serrana Integral 1l",
            "Arroz Branco Lagoa Tipo 1 5kg",
            "Café Torrado E Moído Da Praça Tradicional 500g",
            "Feijão Preto Lagoa 1kg",
            "Papel Higiênico Nuvem Folha Dupla 30 Metros Leve 12 Pague 11 Rolos",
            "Banana Prata Aprox. 500g",
            "Água Mineral Fonte Clara Com Gás 500ml",
            "Bala De Goma Docinho Sortida 100g",
            "Leite Uht Serrana Desnatado 1l",
            "Arroz Branco Lagoa Tipo 1 1kg",
            "Papel Higiênico Nuvem Folha Simples 30 Metros Com 4 Rolos",
        ],
        StoreId::GuanabaraDomPedro | StoreId::GuanabaraDAlmeida | StoreId::GbMix => [
            "LEITE UHT SERRANA INTEGRAL 1L",
            "ARROZ BRANCO LAGOA T1 5KG",
            "CAFE DA PRACA TRADICIONAL 500G",
            "FEIJAO PRETO LAGOA 1KG",
            "PAPEL HIG NUVEM FOLHA DUPLA 30M C/12",
            "BANANA PRATA KG",
            "AGUA MINERAL FONTE CLARA COM GAS 500ML",
            "BALA GOMA DOCINHO 100G",
            "LEITE UHT SERRANA DESNATADO 1L",
            "ARROZ BRANCO LAGOA T1 1KG",
            "PAPEL HIG NUVEM FOLHA SIMPLES 30M C/4",
        ],
        StoreId::Nicolini => [
            "LEITE LV SERRANA INTEGRAL 1L",
            "ARROZ LAGOA BCO T1 5KG",
            "CAFE PO DA PRACA TRAD 500G",
            "FEIJAO PRETO LAGOA T1 1KG",
            "PAPEL HIG NUVEM FD 30MT 12U",
            "BANANA PRATA 1KG",
            "AGUA MIN FONTE CLARA C/GAS 500ML",
            "BALA GOMA DOCINHO SORTIDA 100G",
            "LEITE LV SERRANA DESN 1L",
            "ARROZ LAGOA BCO T1 1KG",
            "PAPEL HIG NUVEM FS 30MT 4U",
        ],
        StoreId::Peruzzo => [
            "LEITE SERRANA INTEGRAL 1L",
            "ARROZ LAGOA BRANCO T1 5KG",
            "CAFE DA PRACA TRADICIONAL 500G",
            "FEIJAO LAGOA PRETO 1KG",
            "PAPEL HIGIENICO NUVEM FOLHA DUPLA 30M 12 ROLOS",
            "FRUTI - BANANA PRATA KG",
            "AGUA FONTE CLARA COM GAS 500ML",
            "BALA DOCINHO GOMA 100G",
            "LEITE SERRANA DESNATADO 1L",
            "ARROZ LAGOA BRANCO T1 1KG",
            "PAPEL HIGIENICO NUVEM FOLHA SIMPLES 30M 4 ROLOS",
        ],
        StoreId::StokCenter => [
            "Leite Serrana Integral 1l",
            "Arroz Branco Lagoa 5kg",
            "Café Da Praça Tradicional 500g",
            "Feijão Preto Lagoa 1kg",
            "Papel Higiênico Nuvem Folha Dupla 30m 12 Rolos",
            "Banana Prata Bandeja",
            "Água Mineral Fonte Clara Com Gás 500ml",
            "Bala De Goma Docinho 100g",
            "Leite Serrana Desnatado 1l",
            "Arroz Branco Lagoa 1kg",
            "Papel Higiênico Nuvem Folha Simples 30m 4 Rolos",
        ],
    }
}

/// What the delivery costs, in centavos.
pub fn fee(store: StoreId) -> i64 {
    match store {
        StoreId::Treichel | StoreId::GuanabaraDomPedro => 990,
        StoreId::GuanabaraDAlmeida => 1190,
        StoreId::GbMix => 1490,
        StoreId::Nicolini => 999,
        StoreId::Peruzzo => 1250,
        StoreId::StokCenter => 1290,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Offer {
    None,
    /// This was the price before.
    Sale(i64),
    /// The price for members of the club, for this many units.
    Club(i64, i64),
    /// The price of every unit from a number of units on.
    Steps(&'static [(i64, i64)]),
}

fn offer(store: StoreId, good: &str) -> Offer {
    match (store, good) {
        (StoreId::Treichel, "coffee") => Offer::Sale(3690),
        (StoreId::GuanabaraDomPedro, "milk") => Offer::Club(459, 12),
        (StoreId::GuanabaraDAlmeida, "rice") => Offer::Sale(2590),
        (StoreId::GbMix, "paper") => Offer::Club(1590, 3),
        (StoreId::Nicolini, "beans") => Offer::Sale(899),
        (StoreId::Nicolini, "paper") => Offer::Club(1890, 4),
        (StoreId::Peruzzo, "coffee") => Offer::Club(3190, 6),
        (StoreId::StokCenter, "coffee") => Offer::Club(2890, 20),
        (StoreId::StokCenter, "candy") => Offer::Steps(&[(2, 429), (4, 379)]),
        _ => Offer::None,
    }
}

/// What one unit of bananas in the cart weighs, in grams. The name at Nicolini says it, so the shop does not.
fn weight(store: StoreId) -> Option<i64> {
    match store {
        StoreId::Treichel | StoreId::Peruzzo | StoreId::StokCenter => Some(500),
        StoreId::GuanabaraDomPedro | StoreId::GuanabaraDAlmeida => Some(100),
        StoreId::GbMix => Some(1000),
        StoreId::Nicolini => None,
    }
}

#[derive(Clone, Debug)]
pub struct Product {
    pub sku: String,
    pub name: String,
    pub ean: Option<&'static str>,
    pub department: &'static str,
    /// None for the products that no test needs by name. They have no picture either.
    pub good: Option<&'static str>,
    pub picture: Option<&'static str>,
    /// In centavos, without the club and without the steps.
    pub price: i64,
    pub offer: Offer,
    /// In units.
    pub stock: i64,
    /// In grams, for goods that the shop weighs.
    pub weight: Option<i64>,
}

impl Product {
    /// What an amount costs, in centavos. Carts count in thousandths of a unit or of a kilogram.
    pub fn total(&self, amount: i64) -> i64 {
        let cost = |price: i64, amount: i64| (price * amount + 500) / 1000;
        match self.offer {
            Offer::Club(price, limit) => {
                let cheap = amount.min(limit * 1000);
                cost(price, cheap) + cost(self.price, amount - cheap)
            }
            Offer::Steps(steps) => {
                let step = steps.iter().rfind(|(from, _)| from * 1000 <= amount);
                cost(step.map_or(self.price, |(_, price)| *price), amount)
            }
            Offer::None | Offer::Sale(_) => cost(self.price, amount),
        }
    }

    /// One unit in a cart that counts weighed goods in kilograms, in thousandths.
    pub fn unit(&self) -> i64 {
        self.weight.unwrap_or(1000)
    }

    /// Whether such a cart takes this amount: only whole units, and never more than the store has.
    pub fn can_sell(&self, amount: i64) -> bool {
        amount % self.unit() == 0 && amount <= self.stock * self.unit()
    }

    /// "arroz-branco-lagoa-tipo-1-5kg"
    pub fn slug(&self) -> String {
        slug(&self.name)
    }

    pub fn image(&self) -> Option<String> {
        Some(format!("https://pictures.example/{}.svg", self.picture?))
    }
}

pub fn slug(name: &str) -> String {
    let name = fold(name);
    name.split_whitespace().collect::<Vec<_>>().join("-")
}

/// Writes an amount in thousandths as the stores do: 0.3, and never 0.30000000000000004.
pub fn decimal(amount: i64) -> f64 {
    amount as f64 / 1000.0
}

/// Most stores send prices in reais.
pub fn reais(centavos: i64) -> f64 {
    centavos as f64 / 100.0
}

/// Everything that a store sells. A SKU ends with the place of the product in the list of goods.
pub fn catalog(store: StoreId) -> Vec<Product> {
    // Sewing thread in many colours gives Treichel a second page, and Guanabara more products than one query may have.
    let (first, colours) = match store {
        StoreId::Treichel => (100, 100),
        StoreId::GuanabaraDomPedro | StoreId::GuanabaraDAlmeida => (2000, 12),
        StoreId::GbMix => (4000, 0),
        StoreId::Nicolini => (5000, 0),
        StoreId::Peruzzo => (6000, 0),
        StoreId::StokCenter => (7000, 0),
    };
    let thread = (1..=colours).map(|colour| Product {
        sku: (first + 100 + colour).to_string(),
        name: format!("Linha De Costura Cor {colour}"),
        ean: None,
        department: "Mercearia",
        good: None,
        picture: None,
        price: 350,
        offer: Offer::None,
        stock: 300,
        weight: None,
    });
    let known = GOODS.into_iter().zip(names(store)).zip(prices(store));
    let known = (1..).zip(known).map(|(place, ((good, name), price))| {
        let (good, picture, ean, department) = good;
        // One branch has no candy today, although the website lists it.
        let is_gone = (store, good) == (StoreId::GuanabaraDAlmeida, "candy");
        Product {
            sku: (first + place).to_string(),
            name: name.into(),
            ean,
            department,
            good: Some(good),
            picture: Some(picture),
            price,
            offer: offer(store, good),
            stock: if is_gone { 0 } else { 300 },
            weight: weight(store).filter(|_| good == "bananas"),
        }
    });
    thread.chain(known).collect()
}

/// One of the goods at a store, such as "milk", as the store sells it before a test changes something.
pub fn product(store: StoreId, good: &str) -> Product {
    let mut products = catalog(store).into_iter();
    let found = products.find(|product| product.good == Some(good));
    found.expect("every store has these goods")
}
