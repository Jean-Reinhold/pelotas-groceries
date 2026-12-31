//! The list of the user, and the product that the agent chose for each line.

use groceries::{
    cart::Line,
    db::Db,
    error::{Error, Result},
    product::StoreId,
    specs,
    table::table,
};

/// Splits "leite 1l:6". A text without a number after the last colon is a name with quantity 1.
pub fn split_quantity(text: &str) -> Result<(&str, u32)> {
    match text.rsplit_once(':') {
        Some((name, quantity))
            if quantity.bytes().all(|b| b.is_ascii_digit()) && !quantity.is_empty() =>
        {
            Ok((
                name,
                quantity
                    .parse()
                    .map_err(|_| Error::input(format!("the quantity in '{text}' is too large")))?,
            ))
        }
        _ => Ok((text, 1)),
    }
}

pub fn show_cart(db: &Db, json: bool) -> Result<()> {
    let lines = db.lines()?;
    if json {
        println!(
            "{}",
            serde_json::to_string(&lines).map_err(|e| Error::data(e.to_string()))?
        );
        return Ok(());
    }
    if lines.is_empty() {
        println!("The cart is empty.");
    } else {
        print_lines(&lines);
    }
    Ok(())
}

fn print_lines(lines: &[Line]) {
    let mut rows = vec![
        ["LINE", "QTY", "NAME", "STORE", "PACKS", "PRICE", "PRODUCT"]
            .map(String::from)
            .to_vec(),
    ];
    for line in lines {
        rows.push(vec![
            line.id.to_string(),
            line.quantity.to_string(),
            line.name.clone(),
            line.pick
                .map_or(String::new(), |store| format!("only {}", store.slug())),
        ]);
        for (store, choice) in &line.choices {
            let price = choice
                .product
                .as_ref()
                .and_then(|p| p.price.map(|price| p.cost(price, 1)))
                .map_or("-".into(), |p| p.to_string());
            let name = choice
                .product
                .as_ref()
                .map_or("nothing suitable", |p| &p.name);
            rows.push(vec![
                "".into(),
                "".into(),
                "".into(),
                store.slug().into(),
                choice.packs.to_string(),
                price,
                name.into(),
            ]);
        }
    }
    print!("{}", table(&rows));
}

/// Records the products of a line, and prints only this line. A long list would fill the context of the agent.
pub fn choose(db: &Db, id: i64, choices: &[String], accept: Option<&str>) -> Result<()> {
    let line = db.lines()?.into_iter().find(|line| line.id == id);
    let line = line.ok_or_else(|| Error::input(format!("the cart has no line {id}")))?;
    let mut parsed = Vec::new();
    for text in choices {
        let wrong = || {
            Error::input(format!(
                "'{text}' is not STORE:SKU, STORE:SKUxPACKS or STORE:none"
            ))
        };
        let (store, sku) = text.split_once(':').ok_or_else(wrong)?;
        let store: StoreId = store.parse().map_err(Error::Input)?;
        if sku == "none" {
            parsed.push((store, None, 1));
            continue;
        }
        let (sku, packs) = match sku.rsplit_once('x') {
            Some((sku, packs)) => (sku, packs.parse().map_err(|_| wrong())?),
            None => (sku, line.quantity),
        };
        let product = db.product(store, sku)?.ok_or_else(|| {
            Error::input(format!(
                "{store} has no product {sku} in the database. Run: groceries find"
            ))
        })?;
        if product.price.is_none() {
            return Err(Error::input(format!(
                "no price for {store} {sku} yet. Run groceries find without --offline"
            )));
        }
        parsed.push((store, Some(product), packs));
    }
    let mut refused = Vec::new();
    for (store, product, packs) in &parsed {
        if let Some(product) = product {
            let found = specs::differences(&line.name, line.quantity, product, *packs);
            refused.extend(
                found
                    .into_iter()
                    .map(|text| (*store, format!("{store}, {}: {text}", product.name))),
            );
        }
    }
    let texts: Vec<&str> = refused.iter().map(|(_, text)| text.as_str()).collect();
    if !refused.is_empty() && accept.is_none_or(|reason| reason.trim().is_empty()) {
        return Err(Error::input(format!(
            "nothing changed, because products differ from the line:\n  {}\nChoose another product or number of packs, or use none. If the user accepts the difference, add --accept REASON",
            texts.join("\n  ")
        )));
    }
    // Every choice is valid, so the command changes all of them or none.
    for (store, product, packs) in parsed {
        let note = accept.filter(|_| refused.iter().any(|(differs, _)| *differs == store));
        db.choose(id, store, product.as_ref(), packs, note)?;
    }
    let mut lines = db.lines()?;
    lines.retain(|line| line.id == id);
    print_lines(&lines);
    Ok(())
}
