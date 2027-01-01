# Commands

Your agent runs these commands, and you can run them too. `groceries help COMMAND` lists every option.

## Set up

```bash
groceries setup            # your area and your sign-ins. Run it in your own terminal
groceries status           # what each store still needs, and the command for it
groceries login peruzzo    # sign in on the page of the store, and read your delivery fee
groceries sync             # download the catalogues that are older than 7 days
```

`login` also takes `treichel`, `guanabara-d-almeida`, `gb-mix` and `stok-center`. The two branches of Guanabara share one account.

`login` opens Chrome only when the saved sign-in does not work. There are two ways without that window:

```bash
# Copy the sign-in from a Chrome that you started for programs. It must be on your computer
GROCERIES_CHROME_URL=http://127.0.0.1:9222 groceries login peruzzo

# Give the cookie yourself, for example on a computer without Chrome
pbpaste | groceries login peruzzo --cookie
```

For the second way, sign in to the store in any browser. Open the developer tools, select a request to the store in the network tab, and copy the value of its `Cookie` header. The tool keeps only the cookies that hold the sign-in, and asks the store whether they work. If they do not, the old sign-in stays.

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
groceries pick 1 nicolini  # buy line 1 there, whatever it costs. "any" undoes it
```

Without `xPACKS`, the number of packs is the quantity of the line.

## Set the delivery

```bash
groceries address --cep 96010-300 --neighbourhood Centro
groceries delivery peruzzo 9.90 --minimum 50 --arrives 2027-01-04T17:00
groceries club nicolini
```

`refresh` does not change a fee that you set with `delivery`. `club` makes the comparison use the member prices of that store. Guanabara needs no entry, because it gives its club prices to everybody online.

## Compare and fill

```bash
groceries refresh          # read the prices, the delivery fees and the delivery times again
groceries compare --all
groceries open             # the page in your browser
groceries fill --wait 10   # fill the approved plan and print the result. The button on the page also starts it
groceries paid nicolini    # you paid this order. Its items leave the list
groceries fill --again nicolini   # you emptied this cart and did not pay, so fill it again
groceries close
```

`cart`, `find` and `compare` print JSON with `--json`. A command that fails exits with a nonzero status.
