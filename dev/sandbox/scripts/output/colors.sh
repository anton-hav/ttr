# Everything the output window draws: 16, 256 and true colors, attributes, tabs, wide chars.
for c in 30 31 32 33 34 35 36 37; do printf '\033[%sm %s \033[0m' "$c" "$c"; done; echo
for c in 90 91 92 93 94 95 96 97; do printf '\033[%sm %s \033[0m' "$c" "$c"; done; echo
for c in 40 41 42 43 44 45 46 47; do printf '\033[30;%sm %s \033[0m' "$c" "$c"; done; echo
i=16
while [ $i -lt 232 ]; do printf '\033[48;5;%sm  \033[0m' "$i"; i=$((i + 6)); done; echo
i=0
while [ $i -le 255 ]; do printf '\033[48;2;%s;80;%sm \033[0m' "$i" $((255 - i)); i=$((i + 8)); done; echo
printf '\033[1mbold\033[0m \033[2mdim\033[0m \033[3mitalic\033[0m \033[4munderline\033[0m \033[7mreversed\033[0m \033[9mcrossed\033[0m\n'
printf 'tab\there\tand\there\n'
printf 'wide: 王美人 🎉 Иван\n'
printf '\033]0;a window title, dropped\007a link: \033]8;;https://example.com\033\\example\033]8;;\033\\\n'
