# What compiler/ uses and Water 0.4.0 does not have yet, in the words of 0.4.0. For `sed -E -f`.
s/^( *with [a-z_]+) = ([A-Za-z_.]+):$/\1: \2:/
s/^( *with [a-z_]+) = Scope\./\1: Scope = Scope./
# x[a..]
s/([A-Za-z_][A-Za-z_0-9.]*)\[([^][]*)\.\.\]/\1[\2..\1.len()]/g
# x.last()
s/([A-Za-z_][A-Za-z_0-9.]*)\.last\(\)/\1.get(\1.len() - 1)/g
# x.append!(y) as a statement
s/^( *)([A-Za-z_][A-Za-z_0-9.]*)\.append!\((.*)\)$/\1for item_ in \3:\
\1  \2.push!(item_)/
