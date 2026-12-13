# Report 2.12: UTF-8 file names and content, paths with spaces.
mkdir -p "sp ace/d ir" тест
echo содержимое > "sp ace/d ir/f.txt"
echo фф > тест/ф.txt
cat "sp ace/d ir/f.txt" тест/ф.txt
touch файл.txt
ls | sort
