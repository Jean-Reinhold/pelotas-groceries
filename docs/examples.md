# Examples

These are real sessions in [omp](https://omp.sh) with Claude Opus 5.6 on medium effort, recorded on December 28, 2026. Each one used an empty anonymous cart. The videos shorten the waiting times and end with the cart page of the store. Prices change, and an agent can choose other products for the same question. The store has a minimum order of R$ 200, so the first and the last cart need more products before you can check out.

## Compare products

**Ask**

> Qual o papel higiênico mais barato por rolo? Não só o mais barato, quero manter uma boa gramatura

> Boa! Coloca 2 pacotes no carrinho

**Show**

![The agent compares toilet paper and adds two packs](media/papel.gif)

[Download the video](media/papel.mp4?raw=true)

The cheapest roll costs R$ 0,87, but it has only 20 meters, so it costs about 16% more per meter than the one that the agent recommends. The store does not give the grammage, so the agent says that and compares only double-ply paper.

![The answer, with a table of prices per pack, roll and 10 meters](media/papel-resposta.png)

The cart on the website after the second message:

![The cart page with two packs for R$ 27,08](media/papel-loja.png)

## Plan within a budget

**Ask**

> Coloca no carrinho um churrasco para 6 pessoas, até R$ 300

**Show**

![The agent plans a barbecue and fills the cart](media/churrasco.gif)

[Download the video](media/churrasco.mp4?raw=true)

The store's search does not understand "a barbecue for 6". The agent turns it into a list, searches for all the products in one command, and stays below the limit.

![The answer, with 12 products for R$ 280,05](media/churrasco-resposta.png)

![The cart page with the barbecue products](media/churrasco-loja.png)

## Shop for a recipe

**Ask**

> Quero fazer 10 pães para 5 pessoas, monta o carrinho

**Show**

![The agent buys the ingredients for ten bread rolls](media/paes.gif)

[Download the video](media/paes.mp4?raw=true)

The agent says how it understood the question, 10 small rolls, and gives the recipe that the quantities come from. It also offers to remove what you already have at home.

![The answer, with 5 ingredients and the recipe](media/paes-resposta.png)

![The cart page with the ingredients](media/paes-loja.png)

## More questions to try

- `O que está em oferta em bebidas?`
- `Acha um xampu da Seda até R$ 15`
- `Qual arroz de 5 kg tem o melhor preço por quilo?`
- `Tira a cerveja do carrinho e coloca mais um refrigerante`
