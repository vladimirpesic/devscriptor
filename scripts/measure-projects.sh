#!/usr/bin/env bash
# Measure Devscriptor's links on real projects against compiler-grade
# indexes of them (scripts/measure-accuracy.py), and fail where a share is below
# its minimum.
#
#   scripts/measure-projects.sh DIRECTORY [PROJECT ...]
#
# Clones each project at a pinned commit into DIRECTORY, installs the pinned
# indexer of its language there, and scans it with the devscriptor binary named
# by DEVSCRIPTOR_BIN (default: target/release/devscriptor). What DIRECTORY
# already has is used again.
#
#   project   language     needs
#   gin       Go           go
#   flask     Python       node, npm
#   hono      TypeScript   node, npm
#   ripgrep   Rust         rust-analyzer
#   json      C#           dotnet
#   fmt       C++          cmake, ninja, a C++ compiler
#   jekyll    Ruby         -
#   http      Dart         dart
#   gson      Java         a JDK 21 (JAVA_HOME_21_X64, else JAVA_HOME)
#   klaxon    Kotlin       the same JDK
#   xml       Scala        the same JDK
#   libuv     C            cmake, ninja, a C compiler
#   express   JavaScript   node, npm
#
# Linux x86_64 only: scip-clang and scip-ruby are downloaded as binaries.
set -euo pipefail

projects=(gin flask hono ripgrep json fmt jekyll http gson klaxon xml libuv express)
if [ $# -eq 0 ]; then
  sed -n '2,/^set /{/^set /d;s/^# \{0,1\}//;p}' "$0"
  exit 2
fi
repository=$(cd "$(dirname "$0")/.." && pwd)
binary=${DEVSCRIPTOR_BIN:-$repository/target/release/devscriptor}
binary=$(cd "$(dirname "$binary")" && pwd)/$(basename "$binary")
mkdir -p "$1/src" "$1/tools" "$1/scip" "$1/log"
work=$(cd "$1" && pwd)
shift
tools=$work/tools

# clone NAME REPOSITORY COMMIT: the project at that commit, in src/NAME.
clone() {
  local to=$work/src/$1
  if [ "$(git -C "$to" rev-parse HEAD 2>/dev/null)" != "$3" ] || [ ! -e "$to/.git" ]; then
    mkdir -p "$to"
    git -C "$to" init -q
    git -C "$to" fetch -q --depth 1 "https://github.com/$2" "$3"
    git -C "$to" checkout -q --force FETCH_HEAD
  fi
}

# download NAME URL SHA256: an indexer's binary, checked before it is used.
download() {
  if [ ! -x "$tools/$1" ]; then
    curl -fsSL -o "$tools/$1.part" "$2"
    echo "$3  $tools/$1.part" | sha256sum -c --quiet
    chmod +x "$tools/$1.part"
    mv "$tools/$1.part" "$tools/$1"
  fi
}

npm_tool() {
  if [ ! -d "$tools/node_modules/@sourcegraph/$1" ]; then
    npm install --prefix "$tools" --ignore-scripts --no-audit --no-fund "@sourcegraph/$1@$2"
  fi
}

scip_clang() {
  download scip-clang \
    https://github.com/sourcegraph/scip-clang/releases/download/v0.4.3/scip-clang-x86_64-linux \
    53921e32f4ac7f9aa2f333769fb8b3f694a1a4f7228a4ff0f92c4ce9019b55a2
}

# java ARGUMENTS..., javac ARGUMENTS...: of the JDK there is.
java() { "${JAVA_HOME_21_X64:-${JAVA_HOME:?names no JDK 21}}/bin/java" "$@"; }
javac() { "${JAVA_HOME_21_X64:-${JAVA_HOME:?names no JDK 21}}/bin/javac" "$@"; }

# fetch LIBRARIES...: the class path of these Maven libraries.
fetch() {
  download coursier \
    https://github.com/coursier/coursier/releases/download/v2.1.24/coursier \
    7aa975f12469726d6bb87852107afe0b8d6f3c82b12a49ef43cc6647c4e057ca
  COURSIER_CACHE=$tools/coursier-cache java -jar "$tools/coursier" fetch --classpath "$@"
}

# scip_java NAME DIRECTORY OF THE SOURCE: the index of what a compiler plugin
# wrote of it into build-NAME/semanticdb.
scip_java() {
  java -cp "$(fetch com.sourcegraph:scip-java_2.13:0.12.3)" \
    com.sourcegraph.scip_java.ScipJava index-semanticdb --cwd "$2" \
    --output "$work/scip/$1.scip" "$work/build-$1/semanticdb"
}

# measure NAME DIRECTORY OF ITS SOURCE, MINIMUMS...: scan it and compare.
measure() {
  local name=$1 root=$work/src/$2
  shift 2
  local database=$work/$name.db
  rm -f "$database" "$database-wal" "$database-shm"
  "$binary" -d "$database" scan "$root" --skip-embeddings > "$work/log/$name.scan" 2>&1
  local minimums=()
  for minimum in "$@"; do minimums+=(--min "$minimum"); done
  python3 "$repository/scripts/measure-accuracy.py" \
    "$root" "$work/scip/$name.scip" "$database" "${minimums[@]}"
}

# indexed NAME: whether its SCIP index is there from an earlier run.
indexed() { [ -s "$work/scip/$1.scip" ]; }

gin() {
  clone gin gin-gonic/gin 6ad6205e9c94a4b8a320219e28c37c29d22a7a2c
  if ! indexed gin; then
    [ -x "$tools/scip-go" ] ||
      GOBIN=$tools go install github.com/scip-code/scip-go/cmd/scip-go@v0.2.10
    (cd "$work/src/gin" && "$tools/scip-go" --output "$work/scip/gin.scip")
  fi >&2
  measure gin gin certain_precision=0.98 recall=0.99 type_precision=0.98 type_recall=0.97
}

flask() {
  clone flask pallets/flask 2c1b30d0503cfb064f1cb252e6614a06915a362a
  if ! indexed flask; then
    npm_tool scip-python 0.6.8
    (cd "$work/src/flask" &&
      node "$tools/node_modules/@sourcegraph/scip-python/index.js" index . \
        --project-name flask --project-version 1 --output "$work/scip/flask.scip")
  fi >&2
  measure flask flask certain_precision=0.97 recall=0.95 type_precision=0.98 type_recall=0.90
}

hono() {
  clone hono honojs/hono 5eb7c15bb11543fca0f2fb8ee0246d3cb8ec9c96
  if ! indexed hono; then
    npm_tool scip-typescript 0.6.2
    (cd "$work/src/hono" &&
      npm install --ignore-scripts --no-audit --no-fund &&
      node "$tools/node_modules/.bin/scip-typescript" index --output "$work/scip/hono.scip")
  fi >&2
  measure hono hono certain_precision=0.98 recall=0.89 type_precision=0.98 type_recall=0.96
}

ripgrep() {
  clone ripgrep BurntSushi/ripgrep af60c2de9d85e7f3d81c78601669468cf02dabab
  if ! indexed ripgrep; then
    (cd "$work/src/ripgrep" &&
      CARGO_TARGET_DIR=$work/build-ripgrep rust-analyzer scip . --output "$work/scip/ripgrep.scip")
  fi >&2
  measure ripgrep ripgrep certain_precision=0.98 recall=0.97 \
    type_precision=0.98 type_recall=0.95
}

json() {
  clone json JamesNK/Newtonsoft.Json 4e13299d4b0ec96bd4df9954ef646bd2d1b5bf2a
  if ! indexed json; then
    [ -x "$tools/dotnet/scip-dotnet" ] ||
      dotnet tool install --tool-path "$tools/dotnet" scip-dotnet --version 0.2.16
    # The SDK it pins is not needed, and one framework is enough.
    rm -f "$work/src/json/Src/global.json"
    (cd "$work/src/json/Src/Newtonsoft.Json" &&
      LibraryFrameworks=net8.0 "$tools/dotnet/scip-dotnet" index Newtonsoft.Json.csproj \
        --output "$work/scip/json.scip")
  fi >&2
  measure json json/Src/Newtonsoft.Json certain_precision=0.97 recall=0.97 \
    type_precision=0.95 type_recall=0.98
}

fmt() {
  clone fmt fmtlib/fmt 407c905e45ad75fc29bf0f9bb7c5c2fd3475976f
  if ! indexed fmt; then
    scip_clang
    (cd "$work/src/fmt" &&
      cmake -G Ninja -B "$work/build-fmt" -DCMAKE_EXPORT_COMPILE_COMMANDS=ON -DFMT_TEST=ON . &&
      "$tools/scip-clang" --compdb-path="$work/build-fmt/compile_commands.json" \
        --index-output-path="$work/scip/fmt.scip")
  fi >&2
  measure fmt fmt certain_precision=0.97 recall=0.93 type_precision=0.97 type_recall=0.92
}

jekyll() {
  clone jekyll jekyll/jekyll 1f319fb273b6cdf876bc6edd38d7477935cdda8c
  if ! indexed jekyll; then
    download scip-ruby \
      https://github.com/sourcegraph/scip-ruby/releases/download/scip-ruby-v0.5.1/scip-ruby-x86_64-linux \
      3b0eec58c00d2c742e182fc9070a048d933ff6485098bcc3e3c8b28fbcf32c8e
    (cd "$work/src/jekyll" &&
      "$tools/scip-ruby" --index-file "$work/scip/jekyll.scip" --gem-metadata jekyll@1 lib)
  fi >&2
  measure jekyll jekyll certain_precision=0.97 recall=0.98 type_precision=0.98 type_recall=0.96
}

http() {
  clone http dart-lang/http 3dff6d3baae03f091b9ca615fc281d12fd4efbfd
  if ! indexed http; then
    export PUB_CACHE=$tools/pub
    (cd "$work/src/http/pkgs/http" &&
      dart pub get &&
      dart pub global activate scip_dart 1.8.1 &&
      dart pub global run scip_dart . -o "$work/scip/http.scip")
  fi >&2
  measure http http/pkgs/http certain_precision=0.97 recall=0.97 \
    type_precision=0.98 type_recall=0.91
}

gson() {
  clone gson google/gson 686fad782d969d8f15c7581a5435a208b810caa7
  if ! indexed gson; then
    local source=$work/src/gson/gson/src/main built=$work/build-gson
    local plugin annotations exports=()
    plugin=$(fetch com.sourcegraph:semanticdb-javac:0.12.3)
    annotations=$(fetch com.google.errorprone:error_prone_annotations:2.41.0)
    # What the compiler plugin that writes the index reads of the compiler.
    for package in api code comp file model tree util; do
      exports+=("-J--add-exports=jdk.compiler/com.sun.tools.javac.$package=ALL-UNNAMED")
    done
    rm -rf "$built"
    mkdir -p "$built"
    find "$source/java" -name '*.java' ! -name module-info.java > "$built/sources"
    javac "${exports[@]}" -nowarn -proc:none -cp "$annotations:$plugin" -d "$built/classes" \
      "-Xplugin:semanticdb -sourceroot:$source -targetroot:$built/semanticdb" \
      "@$built/sources" "$source/java-templates/com/google/gson/internal/GsonBuildConfig.java"
    scip_java gson "$source"
  fi >&2
  measure gson gson/gson/src/main certain_precision=0.98 recall=0.96 \
    type_precision=0.98 type_recall=0.98
}

klaxon() {
  clone klaxon cbeust/klaxon 1173bdc568a6d339b45cf24a6a9c5c2f6847f42d
  if ! indexed klaxon; then
    local source=$work/src/klaxon/klaxon/src/main built=$work/build-klaxon
    local plugin compiler libraries
    plugin=$(fetch --intransitive com.sourcegraph:semanticdb-kotlinc:0.6.0)
    compiler=$(fetch org.jetbrains.kotlin:kotlin-compiler-embeddable:2.2.0)
    libraries=$(fetch org.jetbrains.kotlin:kotlin-stdlib:2.2.0 org.jetbrains.kotlin:kotlin-reflect:2.2.0)
    rm -rf "$built"
    mkdir -p "$built"
    find "$source" -name '*.kt' > "$built/sources"
    java -cp "$compiler" org.jetbrains.kotlin.cli.jvm.K2JVMCompiler -no-stdlib -no-reflect \
      -language-version 2.0 -api-version 2.0 -cp "$libraries" -d "$built/classes" \
      "-Xplugin=$plugin" -P "plugin:semanticdb-kotlinc:sourceroot=$source" \
      -P "plugin:semanticdb-kotlinc:targetroot=$built/semanticdb" "@$built/sources"
    scip_java klaxon "$source"
  fi >&2
  measure klaxon klaxon/klaxon/src/main certain_precision=0.98 recall=0.96 \
    type_precision=0.96 type_recall=0.98
}

xml() {
  clone xml scala/scala-xml dbbfd0f3188913da0e978bcfbb5a45957acf50b4
  local source=$work/src/xml
  # What is only for other versions of Scala, which says some of it again.
  rm -rf "$source/shared/src/main/scala-2.12" "$source/shared/src/main/scala-3"
  if ! indexed xml; then
    local built=$work/build-xml plugin compiler
    plugin=$(fetch --intransitive org.scalameta:semanticdb-scalac_2.13.18:4.14.2)
    compiler=$(fetch org.scala-lang:scala-compiler:2.13.18)
    rm -rf "$built"
    mkdir -p "$built/classes"
    find "$source/shared/src/main" -name '*.scala' > "$built/sources"
    java -cp "$compiler" scala.tools.nsc.Main -usejavacp:false -cp "$compiler" -d "$built/classes" \
      "-Xplugin:$plugin" -Yrangepos "-P:semanticdb:sourceroot:$source" \
      "-P:semanticdb:targetroot:$built/semanticdb" "@$built/sources"
    scip_java xml "$source"
  fi >&2
  measure xml xml certain_precision=0.98 recall=0.95 type_precision=0.95 type_recall=0.93
}

libuv() {
  clone libuv libuv/libuv 5152db2cbfeb5582e9c27c5ea1dba2cd9e10759b
  if ! indexed libuv; then
    scip_clang
    (cd "$work/src/libuv" &&
      cmake -G Ninja -B "$work/build-libuv" -DCMAKE_EXPORT_COMPILE_COMMANDS=ON . &&
      "$tools/scip-clang" --compdb-path="$work/build-libuv/compile_commands.json" \
        --index-output-path="$work/scip/libuv.scip")
  fi >&2
  measure libuv libuv certain_precision=0.98 recall=0.95 type_precision=0.98 type_recall=0.95
}

express() {
  clone express expressjs/express cd7d4397c398a3f3ecadeaf9ef6ac1377bd414c4
  if ! indexed express; then
    npm_tool scip-typescript 0.6.2
    (cd "$work/src/express" &&
      cat > tsconfig.json <<'JSON' &&
{
  "compilerOptions": {
    "allowJs": true, "checkJs": true, "noEmit": true, "strict": false, "types": [],
    "target": "ES2022", "module": "commonjs", "moduleResolution": "node10"
  },
  "include": ["index.js", "lib/**/*.js", "test/**/*.js", "examples/**/*.js"]
}
JSON
      node "$tools/node_modules/.bin/scip-typescript" index --output "$work/scip/express.scip")
  fi >&2
  measure express express certain_precision=0.98 recall=0.97 type_precision=0.98
}

for wanted in "$@"; do
  case " ${projects[*]} " in
    *" $wanted "*) ;;
    *) echo "unknown project '$wanted'; one of: ${projects[*]}" >&2; exit 2 ;;
  esac
done
if [ $# -gt 0 ]; then projects=("$@"); fi

failed=""
for project in "${projects[@]}"; do
  echo "== $project"
  # A subshell with its own `set -e`: one project's failure keeps the others.
  set +e
  (set -e; "$project") 2> "$work/log/$project.log"
  status=$?
  set -e
  if [ $status -ne 0 ]; then
    failed="$failed $project"
    tail -n 20 "$work/log/$project.log"
  fi
done
if [ -n "$failed" ]; then
  echo "failed:$failed" >&2
  exit 1
fi
