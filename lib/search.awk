# Fuzzy product search for Brazilian Portuguese. Run with LC_ALL=C.
#
# mode=index: reads SKU, name and other words separated by tabs. Prints the same with search keys.
# mode=query: reads that index and the query in TREICHEL_QUERY. Prints SKU, score, and 1 when the
# product has every query word.

function fold(s) {
  s = tolower(s)
  gsub(/á|à|â|ã|ä|Á|À|Â|Ã|Ä/, "a", s)
  gsub(/é|è|ê|ë|É|È|Ê|Ë/, "e", s)
  gsub(/í|ì|î|ï|Í|Ì|Î|Ï/, "i", s)
  gsub(/ó|ò|ô|õ|ö|Ó|Ò|Ô|Õ|Ö/, "o", s)
  gsub(/ú|ù|û|ü|Ú|Ù|Û|Ü/, "u", s)
  gsub(/ç|Ç/, "c", s)
  gsub(/ñ|Ñ/, "n", s)
  gsub(/~/, " ", s)
  while (match(s, /[0-9][.,][0-9]/)) s = substr(s, 1, RSTART) "~" substr(s, RSTART + 2)
  gsub(/[^a-z0-9~]+/, " ", s)
  gsub(/~/, ".", s)
  return s
}

# Gives words that sound the same one key: "xampu" and "champu", "melita" and "melitta", "pães" and "pão".
function key(t,   out, i, c) {
  if (length(t) > 3) {
    if (t ~ /(oes|aes)$/) t = substr(t, 1, length(t) - 3) "ao"
    else if (t ~ /[aeo]is$/) t = substr(t, 1, length(t) - 2) "l"
    else if (t ~ /ns$/) t = substr(t, 1, length(t) - 2) "m"
    else if (length(t) > 4 && t ~ /[rz]es$/) t = substr(t, 1, length(t) - 2)
    else if (t ~ /[^s]s$/) t = substr(t, 1, length(t) - 1)
  }
  gsub(/ph/, "f", t); gsub(/sh|ch/, "x", t); gsub(/th/, "t", t); gsub(/y/, "i", t)
  gsub(/que/, "ke", t); gsub(/qui/, "ki", t); gsub(/q/, "k", t)
  gsub(/ce/, "se", t); gsub(/ci/, "si", t); gsub(/c/, "k", t); gsub(/z/, "s", t)
  gsub(/ou/, "o", t); gsub(/ei/, "e", t); gsub(/np/, "mp", t); gsub(/nb/, "mb", t)
  sub(/^h/, "", t)
  out = ""
  for (i = 1; i <= length(t); i++) {
    c = substr(t, i, 1)
    if (c != substr(out, length(out)) || c ~ /[0-9]/) out = out c
  }
  return out
}

# Fills out[1..n] with the keys of a text. Sizes get one form, so "1 litro", "1l" and "1000ml" are equal.
function words(s, out,   parts, n, i, count, t, unit, amount) {
  n = split(fold(s), parts, " ")
  count = 0
  for (i = 1; i <= n; i++) {
    t = parts[i]
    if (t ~ /^[0-9.]+$/ && i < n && parts[i + 1] ~ UNIT) t = t parts[++i]
    unit = t
    sub(/^[0-9.]+/, "", unit)
    if (unit != t && unit ~ UNIT) {
      amount = t + 0
      if (unit ~ /^(k|l)/) amount *= 1000
      t = "=" amount (unit ~ /^(k|g)/ ? "g" : "ml")
    } else if (t in STOP) continue
    else if (t !~ /^[0-9.]+$/) t = key(t)
    if (t != "") out[++count] = t
  }
  return count
}

function join(list, n,   s, i) {
  s = ""
  for (i = 1; i <= n; i++) s = s (i > 1 ? " " : "") list[i]
  return s
}

# Edit distance with swapped neighbours as one edit. Returns limit + 1 when it is above the limit.
function distance(a, b, limit,   la, lb, i, j, cost, best, low, d) {
  la = length(a); lb = length(b)
  if (la - lb > limit || lb - la > limit) return limit + 1
  for (j = 0; j <= lb; j++) d[0, j] = j
  for (i = 1; i <= la; i++) {
    d[i, 0] = i
    low = i
    for (j = 1; j <= lb; j++) {
      cost = substr(a, i, 1) != substr(b, j, 1)
      best = d[i - 1, j - 1] + cost
      if (d[i - 1, j] + 1 < best) best = d[i - 1, j] + 1
      if (d[i, j - 1] + 1 < best) best = d[i, j - 1] + 1
      if (i > 1 && j > 1 && substr(a, i, 1) == substr(b, j - 1, 1) && substr(a, i - 1, 1) == substr(b, j, 1) \
        && d[i - 2, j - 2] + 1 < best) best = d[i - 2, j - 2] + 1
      d[i, j] = best
      if (best < low) low = best
    }
    if (low > limit) return limit + 1
  }
  return d[la, lb]
}

# Fills match_score[q, word] for each word in the store that can stand for the query word.
function find_words(q,   w, len, limit, edits, found, first) {
  found = 0
  if (q in docs) { match_score[q, q] = 1; found = docs[q] }
  if (q !~ /^[a-z]/) return found
  len = length(q)
  if (len >= 4)
    for (w in docs)
      if (w != q && index(w, q) == 1) { match_score[q, w] = 0.85; found += docs[w] }
  if (found) return found
  for (w in joined)
    if (joined[w] == q) { match_score[q, w] = 0.95; found++ }
  if (found || len < 4) return found
  limit = len < 6 ? 1 : len < 9 ? 2 : 3
  first = substr(q, 1, 1)
  for (w in docs) {
    if (w !~ /^[a-z]/ || length(w) < 3) continue
    edits = distance(q, w, limit)
    if (edits > limit || (edits > 1 && substr(w, 1, 1) != first)) continue
    match_score[q, w] = 1 - edits / (length(w) > len ? length(w) : len)
    found += docs[w]
  }
  return found
}

BEGIN {
  FS = OFS = "\t"
  UNIT = "^(kg|kilo|kilos|quilo|quilos|g|gr|grs|grama|gramas|ml|l|lt|lts|litro|litros)$"
  split("a o as os e de da do das dos em no na nos nas ao para pra p c por aprox", list, " ")
  for (i in list) STOP[list[i]] = 1
  if (mode == "query") query_count = words(ENVIRON["TREICHEL_QUERY"], asked)
}

mode == "index" {
  n = words($2, name_words)
  m = words($3, other_words)
  print $1, join(name_words, n), join(other_words, m)
  next
}

{
  sku[NR] = $1; name[NR] = $2; other[NR] = $3
  split("", seen)
  n = split($2 " " $3, list, " ")
  for (i = 1; i <= n; i++) if (!(list[i] in seen)) { seen[list[i]] = 1; docs[list[i]]++ }
  # "cocacola" has to find "coca cola".
  n = split($2, list, " ")
  for (i = 1; i < n; i++) joined[list[i] " " list[i + 1]] = list[i] list[i + 1]
}

END {
  if (mode != "query") exit
  for (i = 1; i <= query_count; i++) {
    found = find_words(asked[i])
    # Rare words say more about the product than common words.
    weight[i] = log(1 + NR / (1 + found))
    if (!found) weight[i] /= 2
    total += weight[i]
  }
  for (r = 1; r <= NR; r++) {
    n = split(name[r], list, " ")
    m = split(other[r], extra, " ")
    covered = 0; head = 0; every = 1
    for (i = 1; i <= query_count; i++) {
      q = asked[i]; best = 0
      for (j = 1; j <= n; j++) {
        s = 0
        if ((q, list[j]) in match_score) s = match_score[q, list[j]]
        if (j < n && (q, list[j] " " list[j + 1]) in match_score) s = match_score[q, list[j] " " list[j + 1]]
        if (s > best) best = s
        # A Portuguese product name starts with what the product is.
        if (j <= 2 && s * (j == 1 ? 0.25 : 0.1) > head) head = s * (j == 1 ? 0.25 : 0.1)
      }
      for (j = 1; j <= m; j++)
        if ((q, extra[j]) in match_score && 0.7 * match_score[q, extra[j]] > best) best = 0.7 * match_score[q, extra[j]]
      covered += weight[i] * best
      if (best < 0.5 && q != "kom") every = 0
    }
    if (covered < 0.3 * total || covered == 0) continue
    # The store lists popular products first, so the position breaks ties.
    printf "%s\t%.4f\t%d\n", sku[r], covered / total + head - (n > 12 ? 12 : n) * 0.008 - 0.05 * r / NR, every
  }
}
