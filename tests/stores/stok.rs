//! Stok Center runs on VIPCommerce. A visitor sees the prices, and only a customer has a cart.

use super::{
    Answer, Request, SECRET, Shelf, Shop, Site,
    products::{Offer, Product, decimal, reais},
    secret, token,
};
use groceries::product::StoreId;
use serde_json::{Value, json};

const HOST: &str = "www.stokonline.com.br";
const API: &str = "services.vipcommerce.com.br";
const DEPARTMENTS: &str = "classificacoes_mercadologicas";
const ADDRESS: &str = "5";
/// The service gives fewer products per page than the tool asks for.
const PER_PAGE: usize = 3;

pub struct Stok {
    customer: String,
    visitor: String,
    session: String,
}

pub fn site() -> Site {
    let shop = Stok {
        customer: token(),
        visitor: token(),
        session: format!("{}/1", secret()),
    };
    Site::new(&[HOST, API], &[StoreId::StokCenter], shop)
}

fn data(value: Value) -> Option<Answer> {
    Some(Answer::json(200, json!({"success": true, "data": value})))
}

fn refuse(status: u16, reason: &str) -> Option<Answer> {
    let answer = json!({"success": false, "error": reason});
    Some(Answer::json(status, answer))
}

impl Shop for Stok {
    fn answer(&mut self, shelves: &mut [Shelf], request: &Request) -> Option<Answer> {
        let shelf = &mut shelves[0];
        let parts = request.parts();
        let method = request.method.as_str();
        if request.host == HOST {
            return match (method, &parts[..]) {
                ("GET", ["carrinho"]) => self.page(request, &[(shelf, &shelf.carts[shelf.open])]),
                _ => None,
            };
        }
        let ["api-admin", "v1", "org", "130", "filial", "1", path @ ..] = &parts[..] else {
            return None;
        };
        let bearer = request.header("authorization").unwrap_or_default();
        let token = bearer.strip_prefix("Bearer ").unwrap_or_default();
        let is_customer = token == self.customer;
        let is_page = request.header("domainkey") == Some("stokonline.com.br")
            && request.header("organizationid") == Some("130")
            && request.header("sessao-id") == Some(&self.session);
        if !is_page || !is_customer && token != self.visitor {
            return refuse(401, "Token inválido");
        }
        let path = match path {
            ["loja", "clientes", "enderecos", "getEnderecosEntrega"] if method == "GET" => {
                return if is_customer {
                    data(json!([
                        {"id": 4, "principal": false, "logradouro": SECRET}, {"id": 5, "principal": true, "logradouro": SECRET}
                    ]))
                } else {
                    refuse(401, "Cliente não identificado")
                };
            }
            ["centro_distribuicao", "1", "loja", path @ ..] => path,
            _ => return None,
        };
        match (method, path) {
            ("GET", [DEPARTMENTS, "departamentos", "arvore"]) => {
                let names = (1..).zip(shelf.departments());
                let department = |(id, name): (usize, &str)| json!({"classificacao_mercadologica_id": id, "descricao": name});
                data(names.map(department).collect())
            }
            ("GET", [DEPARTMENTS, "departamentos", id, "produtos"]) => {
                let place = id.parse::<usize>().ok()?.checked_sub(1)?;
                let products = shelf.department(shelf.departments().get(place)?);
                let page = request.value("page")?.parse::<usize>().ok()?;
                let mut pages = products.chunks(PER_PAGE);
                let paginator = json!({"page": page, "total_pages": pages.len()});
                let items = pages.nth(page.checked_sub(1)?)?.iter();
                let items: Vec<Value> = items.map(|product| item(product)).collect();
                Some(Answer::json(
                    200,
                    json!({"success": true, "data": items, "paginator": paginator}),
                ))
            }
            ("GET", ["produtos", sku, "detalhes"]) => match shelf.product(sku) {
                Some(product) => data(json!({"produto": item(product)})),
                None => refuse(404, "Produto não encontrado"),
            },
            _ if !is_customer => refuse(401, "Cliente não identificado"),
            // This only calculates, although the word checkout is in the address.
            ("GET", ["compras", "checkout", "calcular_frete", order @ ..]) => {
                let ["endereco", ADDRESS, "total_itens", units] = order else {
                    return None;
                };
                units.parse::<u32>().ok().filter(|units| *units > 0)?;
                let service = |fee: i64, pickup: bool, staff: bool, end: &str| json!({"frete": reais(fee), "retirada_loja": pickup, "exclusivo_televendas": staff, "data_entrega": end});
                data(json!([
                    service(0, true, false, "2099-12-30 10:00:00"),
                    service(0, false, true, "2099-12-30 10:00:00"),
                    service(shelf.fee, false, false, "2099-12-31 09:00:00"),
                ]))
            }
            ("GET", ["carrinhos"]) => data(cart(shelf)),
            ("POST", ["carrinhos", "atualizar_item", "omnichannel"]) => {
                let change = request.json()?;
                let sku = change["mercadoria_id"].as_u64()?.to_string();
                let quantity = change["quantidade"]
                    .as_i64()
                    .filter(|quantity| *quantity > 0)?;
                let product = shelf.product(&sku).filter(|_| change["tipo"] == 1)?;
                let most = most(product);
                if quantity > most {
                    return refuse(400, &format!("Quantidade <b>máxima</b>: {most}"));
                }
                shelf.cart().put(&sku, quantity * 1000);
                shelf.changes += 1;
                data(cart(shelf))
            }
            ("DELETE", ["carrinhos", "remover_item", line]) => {
                let mut lines = shelf.carts[shelf.open].lines.iter();
                let sku = lines
                    .find(|(sku, _)| line_id(sku).to_string() == **line)?
                    .0
                    .clone();
                shelf.cart().put(&sku, 0);
                shelf.changes += 1;
                data(cart(shelf))
            }
            _ => None,
        }
    }

    fn cookies(&self) -> String {
        let quoted = |token: &str| format!("%22{token}%22");
        format!(
            "cliente-token={}; vip-token={}; sessao-id={}",
            quoted(&self.customer),
            quoted(&self.visitor),
            self.session.replace('/', "%2F")
        )
    }

    fn expire(&mut self) {
        self.customer = token();
    }
}

/// The cart refuses more units than the store has or than the offer allows.
fn most(product: &Product) -> i64 {
    match product.offer {
        Offer::Club(_, limit) => product.stock.min(limit),
        _ => product.stock,
    }
}

/// The number of a line in the cart is another one than the number of the product.
fn line_id(sku: &str) -> u64 {
    900_000 + sku.parse::<u64>().unwrap_or_default()
}

fn cart(shelf: &Shelf) -> Value {
    let line = |(sku, amount): &(String, i64)| {
        let total = shelf.product(sku)?.total(*amount);
        Some(json!({
            "item_id": line_id(sku), "tipo": 1, "produto_id": sku.parse::<u64>().ok()?,
            "quantidade": amount / 1000, "preco": reais(total * 1000 / amount)
        }))
    };
    let lines = &shelf.carts[shelf.open].lines;
    json!({"itens": lines.iter().filter_map(line).collect::<Vec<_>>()})
}

fn item(product: &Product) -> Value {
    let text = |centavos: i64| format!("{:.2}", reais(centavos));
    let price = text(product.price);
    let offer = |name: &str, kind: u32, lower: i64, from: i64, limit: i64| {
        json!({
            "nome": name, "tipo_oferta_id": kind, "preco_antigo": price, "preco_oferta": text(lower),
            "quantidade_minima": from, "quantidade_maxima": limit
        })
    };
    let offer = match product.offer {
        Offer::Club(lower, limit) => offer("Clube", 1, lower, 1, limit),
        Offer::Steps(steps) => {
            let range =
                |(from, price): &(i64, i64)| json!({"quantidade": from, "valor": text(*price)});
            let mut offer = offer("Leve Mais Pague Menos", 7, product.price, 1, 10_000);
            // The store lists the ranges in any order.
            offer["faixas_precos"] = steps.iter().rev().map(range).collect();
            offer
        }
        _ => Value::Null,
    };
    json!({
        "produto_id": product.sku.parse::<u64>().ok(), "descricao": product.name, "link": product.slug(),
        "imagem": product.picture.map(|picture| format!("{picture}.svg")), "disponivel": product.stock > 0, "preco": price,
        "quantidade_maxima": product.stock.to_string(), "codigo_barras": product.ean, "oferta": offer,
        "unidade_sigla": if product.weight.is_some() { "KG" } else { "UN" },
        "quantidade_unidade_diferente": decimal(product.unit())
    })
}
