# What compiler/ and site/page/ use and Water 0.6.0 does not have yet, in the words of 0.6.0. For `sed -E -f`, also
# that of macOS, which does not know `\b`.
# `Duration`, and `ns` behind a number
s/(: |-> )Duration([^A-Za-z0-9_]|$)/\1Int\2/g
s/([0-9])\.ns([^A-Za-z0-9_]|$)/\1\2/g
# `x!` for an argument that the call changes, which was `&x`. It is a variable with its parts, such as `g.fs[g.top].moved!`.
s/([A-Za-z_][A-Za-z0-9_]*(\.[A-Za-z0-9_]+|\[([^][]|\[([^][]|\[[^][]*\])*\])*\])*)!([,)]|$)/\&\1\5/g
