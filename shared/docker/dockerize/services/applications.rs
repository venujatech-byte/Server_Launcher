//! Application profiles use fixed launch arguments and install from reviewed project files.

use super::{Facts, Profile, Setup::*};

pub(super) fn profile(command: &str, facts: &Facts) -> Option<Profile> {
    let m = &facts.manifests;
    let has = |dep| m.dependencies.contains(&dep);
    let npm = |name, port, cmd| Profile::new(name, "node", port, Npm, cmd);
    let python = |name, port, cmd| {
        let base = python_image(m.python.as_deref());
        let profile = Profile::new(name, base, port, Python, cmd);
        if base.is_empty() {
            profile.note("Choose a Python image matching requires-python. The range needs manual review.")
        } else {
            profile
        }
    };
    let source = |name, image, port, steps, cmd| Profile::new(name, image, port, Source(steps), cmd);
    let dev = || {
        if has("next") {
            Some(npm("Next.js", 3000, "npm run dev -- --hostname 0.0.0.0 --port @port"))
        } else if has("nuxt") {
            Some(npm("Nuxt", 3000, "npx --no-install nuxi dev --host 0.0.0.0 --port @port"))
        } else if has("astro") {
            Some(npm("Astro", 4321, "npm run dev -- --host 0.0.0.0 --port @port"))
        } else if has("@sveltejs/kit") {
            Some(npm("SvelteKit", 5173, "npm run dev -- --host 0.0.0.0 --port @port"))
        } else if facts.vite {
            None
        } else if m.scripts.contains("dev") {
            Some(npm("npm development server", 3000, "npm run dev"))
        } else {
            None
        }
    };
    let command = if command.is_empty() {
        if m.has("manage.py") || has("django") { "django" }
        else if has("fastapi") { "fastapi" }
        else if has("flask") { "flask" }
        else if m.has("artisan") || has("laravel") { "laravel" }
        else if m.has("pom.xml") { "maven" }
        else if m.has("go.mod") { "air" }
        else if m.has("Cargo.toml") { "cargo watch -x run" }
        else if m.has("mix.exs") { "mix phx.server" }
        else if m.has("Gemfile") { "rails" }
        else if m.has("global.json") { "dotnet watch run" }
        else if m.has("firebase.json") { "firebase emulators:start" }
        else if has("@angular/core") { "ng serve" }
        else if has("@nestjs/core") { "npm run start:dev" }
        else if has("@strapi/strapi") { "npm run develop" }
        else if has("expo") { "npx expo start" }
        else if has("react-native") { "npx react-native start" }
        else if m.scripts.contains("dev") { "npm run dev" }
        else if m.scripts.contains("start") { "npm start" }
        else if m.has("server.js") { "node server.js" }
        else if m.has("index.js") { "node index.js" }
        else { return None }
    } else { command };
    Some(match command {
        "npm run dev" => return dev(),
        "npm start" => npm("Node.js", 3000, "npm start"),
        "npx nuxi dev" => npm("Nuxt", 3000, "npx --no-install nuxi dev --host 0.0.0.0 --port @port"),
        "ng serve" => npm("Angular", 4200, "npx --no-install ng serve --host 0.0.0.0 --port @port"),
        "npm run storybook" => npm("Storybook", 6006, "npm run storybook -- --host 0.0.0.0 --port @port --ci"),
        "node server.js" | "node index.js" if !m.has("package.json") => {
                let cmd = if command == "node server.js" { "node server.js" } else { "node index.js" };
                source("Node.js", "node:24-bookworm-slim", 3000, "", cmd)
                    .note("No package.json found. Only built-in Node modules are available.")
            }
        "node server.js" => npm("Node / Express", 3000, "node server.js"),
        "node index.js" => npm("Node / Express", 3000, "node index.js"),
        "npm run start:dev" => npm("NestJS", 3000, "npm run start:dev"),
        "npm run develop" => npm("Strapi", 1337, "npm run develop"),
        "npx react-native start" => npm("React Native Metro", 8081, "npx --no-install react-native start --host 0.0.0.0 --port @port"),
        "npx expo start" => npm("Expo", 8081, "npx --no-install expo start --lan --port @port"),
        "fastapi" | "uvicorn main:app --reload --port 8000" => {
            let cmd = if m.has("app.py") && !m.has("main.py") {
                "uvicorn app:app --host 0.0.0.0 --port @port"
            } else {
                "uvicorn main:app --host 0.0.0.0 --port @port"
            };
            python("FastAPI", 8000, cmd)
        }
        "flask" | "flask run --port 5000 --debug" => {
            let cmd = if m.has("main.py") && !m.has("app.py") {
                "flask --app main run --host 0.0.0.0 --port @port"
            } else {
                "flask run --host 0.0.0.0 --port @port"
            };
            python("Flask", 5000, cmd)
        }
        "django" | "python manage.py runserver 0.0.0.0:8000" =>
            python("Django", 8000, "python manage.py runserver 0.0.0.0:@port --noreload")
                .note("Configure Django allowed hosts and database settings at runtime."),
        "maven" | "./mvnw spring-boot:run" => source("Spring Boot", "maven:3-eclipse-temurin-21", 8080,
            "RUN mvn -B -DskipTests package\n", "mvn spring-boot:run -Dspring-boot.run.arguments=--server.port=@port"),
        "air" => source("Go", "golang:bookworm", 8080, "RUN go build -o /usr/local/bin/server .\n", "/usr/local/bin/server")
            .note("Builds the root Go package. Air and host file watching are omitted."),
        "cargo watch -x run" => source("Rust", "rust:bookworm", 8080, "RUN cargo build --release\n", "cargo run --release")
            .note("Runs the compiled default binary without Cargo Watch."),
        "laravel" | "php artisan serve --port 8000" => source("Laravel", "php:8.3-cli", 8000,
            "COPY --from=composer:2 /usr/bin/composer /usr/local/bin/composer\nRUN apt-get update && apt-get install -y unzip libonig-dev && docker-php-ext-install mbstring pdo_mysql && composer install --no-interaction --prefer-dist\n",
            "php artisan serve --host=0.0.0.0 --port=@port").note("Provide APP_KEY and database settings at runtime."),
        "rails" | "bin/rails server -p 3000" => source("Ruby on Rails", "ruby:3.3", 3000,
            "RUN bundle install\n", "bundle exec rails server -b 0.0.0.0 -p @port"),
        "dotnet watch run" => source("ASP.NET Core", "mcr.microsoft.com/dotnet/sdk:8.0", 5000,
            "RUN dotnet build\n", "dotnet run --no-build --no-launch-profile --urls http://0.0.0.0:@port"),
        "mix phx.server" => source("Phoenix", "elixir:1.18", 4000,
            "RUN mix local.hex --force && mix local.rebar --force && mix deps.get && mix compile\n", "mix phx.server")
            .note("Configure the Phoenix endpoint to listen on all container interfaces."),
        "firebase emulators:start" => source("Firebase Emulator Suite", "node:22-bookworm", 4000,
            "COPY --from=eclipse-temurin:21-jre /opt/java/openjdk /opt/java/openjdk\nENV PATH=/opt/java/openjdk/bin:$PATH\nRUN npm install -g firebase-tools\n",
            "firebase emulators:start").note("Set emulator hosts to 0.0.0.0 in firebase.json and publish additional ports as needed."),
        "caddy run --config ./Caddyfile" => source("Caddy", "caddy:2", 80, "",
            "caddy run --config /app/Caddyfile").note("Review the Caddyfile listener and content root."),
        _ => return None,
    })
}

// shortcut: only infer floating minor tags for whole-minor ranges. Review patch pins manually.
fn python_image(requirement: Option<&str>) -> &'static str {
    let Some(range) = requirement else { return "python:3.12-slim" };
    for (minor, image) in [
        (12, "python:3.12-slim"), (13, "python:3.13-slim"), (14, "python:3.14-slim"),
        (11, "python:3.11-slim"), (10, "python:3.10-slim"),
    ] {
        if range.split(',').all(|term| {
            let term = term.trim();
            if matches!(term, ">=3" | ">=3.0" | "<4" | "<4.0" | "==3.*") {
                return true;
            }
            let Some((op, version)) = term.split_once("3.") else { return false };
            let op = op.trim_end();
            let number = match op {
                ">=" | "<" => version.strip_suffix(".0").unwrap_or(version),
                "==" | "!=" if version.ends_with(".*") => &version[..version.len() - 2],
                _ => return false,
            };
            let Ok(bound) = number.parse::<u16>() else { return false };
            match op {
                ">=" => minor >= bound,
                "<" => minor < bound,
                "==" => minor == bound,
                _ => minor != bound,
            }
        }) {
            return image;
        }
    }
    ""
}

pub(super) fn python_setup(facts: &Facts, profile: Profile) -> Result<String, String> {
    let files = &facts.manifests;
    const UVICORN_CHECK: &str = "RUN test -x /app/.venv/bin/uvicorn || { echo 'Add uvicorn to the installed runtime dependencies.' >&2; exit 1; }\n";
    if files.has("uv.lock") {
        if !files.has("pyproject.toml") || files.has("poetry.lock") {
            return Err("Review the Python project. uv.lock needs pyproject.toml and a single lock manager.".into());
        }
        let mut steps = String::from("RUN python -m pip install --no-cache-dir uv\nRUN uv sync --locked --no-dev --no-python-downloads\nENV PATH=/app/.venv/bin:$PATH\n");
        if profile.name == "FastAPI" {
            steps.push_str(UVICORN_CHECK);
        }
        return Ok(steps);
    }
    let install = if files.has("requirements.txt") {
        "-r requirements.txt"
    } else if files.has("pyproject.toml") && (files.has("poetry.lock") || files.poetry_dependencies) {
        let mut steps = String::new();
        if files.has("poetry.lock") {
            steps.push_str("RUN test -s poetry.lock && test -s pyproject.toml || { echo 'Include poetry.lock and pyproject.toml in the build context.' >&2; exit 1; }\n");
        }
        steps.push_str("ENV POETRY_VIRTUALENVS_IN_PROJECT=true\nRUN python -m pip install --no-cache-dir poetry && poetry install --no-root --only main\nENV PATH=/app/.venv/bin:$PATH\n");
        if profile.name == "FastAPI" {
            if !files.dependencies.contains(&"uvicorn") {
                steps.push_str("RUN .venv/bin/python -m pip install --no-cache-dir uvicorn\n");
            }
            steps.push_str(UVICORN_CHECK);
        }
        return Ok(steps);
    } else if files.pep621 {
        "."
    } else { "" };
    let runtime = match profile.name {
        "FastAPI" => "fastapi uvicorn",
        "Flask" => "flask",
        _ => "django",
    };
    Ok(format!("RUN python -m pip install --no-cache-dir {install} {runtime}\n"))
}
