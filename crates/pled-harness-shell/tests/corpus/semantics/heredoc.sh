# Report 2.2: heredocs and here-strings.
n=world
cat <<EOF
hello $n
EOF
cat <<'EOF'
literal $n $(echo no)
EOF
cat <<-EOF
	tabs stripped
	EOF
out=$(cat <<EOT
nested $n
EOT
)
echo "$out"
cat <<< "here-string $n"
cat <<EOF
q: "double" 'single' \$(echo escaped)
EOF
