# Commands

Your agent runs these commands, and you can run them too. `groceries help COMMAND` lists every option.

## Set up

```bash
groceries setup            # your area and your sign-ins. Run it in your own terminal
groceries setup --check    # which stores have a sign-in
groceries login peruzzo    # sign in on the page of the store, and read your delivery fee. Also treichel, stok-center and guanabara-d-almeida
groceries sync             # download catalogues that are older than 7 days
groceries stores           # products and age of each catalogue
```

Only a sign-in opens Chrome. To take a sign-in from a Chrome where you are already signed in, start that Chrome for programs and give its address. It must be on your computer:

```bash
GROCERIES_CHROME_URL=http://127.0.0.1:9222 groceries login peruzzo
```

## Write the list

```bash
groceries add "leite integral 1l:12=Whole milk, 1 L" "arroz branco 5kg:2"
groceries cart
groceries set 1:6
groceries remove 2
groceries clear
```

A line has the form `NAME:QUANTITY=LABEL`. The search needs the Portuguese name. The page shows the label.

## Choose products

```bash
groceries find --limit 5 "leite integral 1l"
groceries find --offline --store nicolini "arroz 5kg"
groceries choose 1 treichel:12921 nicolini:1003923x12 peruzzo:none
groceries choose 1 treichel:4681 --accept "The user prefers this brand"
```

Without `xPACKS`, the number of packs is the quantity of the line.

## Set the delivery

```bash
groceries address --cep 96010-300 --neighbourhood Centro
groceries delivery peruzzo 9.90 --minimum 50 --arrives 2027-01-04T17:00
groceries club nicolini
```

`club` makes the comparison use the member prices of that store. Guanabara needs no entry, because it gives its club prices to everybody online.

## Compare and fill

```bash
groceries refresh          # read the prices of the chosen products again
groceries compare --all
groceries open             # the page in your browser
groceries fill --wait 10   # fill the approved plan and print the result. The button on the page also starts it
groceries close
```

`cart`, `find` and `compare` print JSON with `--json`. A command that fails exits with a nonzero status.
