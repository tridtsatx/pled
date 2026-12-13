# printf formats a script relies on.
printf '%s|%5s|%-5s|%05d|%x|%o|%c|%.2f\n' a b c 42 255 8 xyz 3.14159
printf '%b\n' 'a\tb'
printf '%s\n' a b c
printf '%d%%\n' 50
