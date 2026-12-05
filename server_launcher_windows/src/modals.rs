use crate::remote_desktop::profile::DEFAULT_VNC_PORT;
use crate::commands::CommandModalState;
use crate::config::{
    CustomAction, CustomLink, CustomScript, SavedCommand, ServerConfig, SshRemoteHost,
};
use crate::remote_desktop::ui_kit as kit;
use crate::scripts::ScriptModalState;
use crate::systemd::NewServiceDefinition;
use crate::theme::CompactTooltip as _;
use crate::theme::ThemePalette;
use egui::{Color32, Context, Key, RichText, Rounding, Stroke, Window};
use std::collections::HashMap;

pub struct ServerTemplate {
    pub name: &'static str,
    pub command: &'static str,
    pub stop_command: &'static str,
    pub port: u16,
    pub group: &'static str,
    pub env: &'static [(&'static str, &'static str)],
    pub actions: &'static [(&'static str, &'static str)],
    pub links: &'static [(&'static str, &'static str)],
}

pub const SERVER_TEMPLATES: &[ServerTemplate] = &[
    // --- Cloud Emulators & Local BaaS ---
    ServerTemplate {
        name: "Firebase Emulator Suite",
        command: "firebase emulators:start",
        stop_command: "",
        port: 4000,
        group: "Emulators",
        env: &[],
        actions: &[
            ("Export Data", "firebase emulators:export ./firebase-export"),
            ("Import & Start", "firebase emulators:start --import ./firebase-export"),
        ],
        links: &[
            ("Emulator UI", "http://localhost:4000"),
            ("Auth (9099)", "http://localhost:9099"),
            ("Firestore (8080)", "http://localhost:8080"),
            ("Functions (5001)", "http://localhost:5001"),
            ("Storage (9199)", "http://localhost:9199"),
        ],
    },
    ServerTemplate {
        name: "Supabase (Local CLI)",
        command: "npx supabase start",
        stop_command: "npx supabase stop",
        port: 54323,
        group: "Emulators",
        env: &[],
        actions: &[
            ("Status", "npx supabase status"),
            ("DB Reset", "npx supabase db reset"),
            ("DB Diff", "npx supabase db diff"),
        ],
        links: &[
            ("Studio UI", "http://localhost:54323"),
            ("API Gateway", "http://localhost:54321"),
            ("Inbucket Mail", "http://localhost:54324"),
        ],
    },
    ServerTemplate {
        name: "LocalStack (AWS Emulator)",
        command: "localstack start",
        stop_command: "localstack stop",
        port: 4566,
        group: "Emulators",
        env: &[("SERVICES", "s3,dynamodb,sqs,sns,lambda")],
        actions: &[
            ("Status", "localstack status"),
            ("Health", "curl http://localhost:4566/_localstack/health"),
        ],
        links: &[("Health Check", "http://localhost:4566/_localstack/health")],
    },
    ServerTemplate {
        name: "Azurite (Azure Emulator)",
        command: "npx azurite --location ./azurite-data --silent",
        stop_command: "",
        port: 10000,
        group: "Emulators",
        env: &[],
        actions: &[("Blob Only", "npx azurite-blob --silent")],
        links: &[("Blob Service", "http://localhost:10000")],
    },

    // --- Databases & Stores ---
    ServerTemplate {
        name: "PostgreSQL",
        command: "postgres -D ./data",
        stop_command: "pg_ctl stop -D ./data -m fast",
        port: 5432,
        group: "Database",
        env: &[("PGDATA", "./data")],
        actions: &[
            ("Init DB", "initdb -D ./data"),
            ("Status", "pg_ctl status -D ./data"),
            ("Docker Run", "docker run -d --name local-postgres -p 5432:5432 -e POSTGRES_PASSWORD=postgres postgres:alpine"),
        ],
        links: &[("pgAdmin", "http://localhost:5050")],
    },
    ServerTemplate {
        name: "MySQL",
        command: "mysqld --console",
        stop_command: "mysqladmin -u root shutdown",
        port: 3306,
        group: "Database",
        env: &[],
        actions: &[
            ("Ping", "mysqladmin -u root ping"),
            ("Docker Run", "docker run -d --name local-mysql -p 3306:3306 -e MYSQL_ROOT_PASSWORD=root -e MYSQL_DATABASE=app mysql:latest"),
        ],
        links: &[("phpMyAdmin", "http://localhost:8080")],
    },
    ServerTemplate {
        name: "MariaDB",
        command: "mariadbd --console",
        stop_command: "mariadb-admin -u root shutdown",
        port: 3306,
        group: "Database",
        env: &[],
        actions: &[
            ("Ping", "mariadb-admin -u root ping"),
            ("Docker Run", "docker run -d --name local-mariadb -p 3306:3306 -e MARIADB_ROOT_PASSWORD=root mariadb:latest"),
        ],
        links: &[("phpMyAdmin", "http://localhost:8080")],
    },
    ServerTemplate {
        name: "Redis",
        command: "redis-server",
        stop_command: "redis-cli shutdown",
        port: 6379,
        group: "Database",
        env: &[],
        actions: &[
            ("Ping", "redis-cli ping"),
            ("Monitor", "redis-cli monitor"),
            ("Docker Run", "docker run -d --name local-redis -p 6379:6379 redis:alpine"),
        ],
        links: &[("Redis Insight", "http://localhost:5540")],
    },
    ServerTemplate {
        name: "MongoDB",
        command: "mongod --dbpath ./data/db",
        stop_command: "mongod --shutdown",
        port: 27017,
        group: "Database",
        env: &[],
        actions: &[
            ("Docker Run", "docker run -d --name local-mongo -p 27017:27017 mongo:latest"),
        ],
        links: &[("Mongo Express", "http://localhost:8081")],
    },
    ServerTemplate {
        name: "PocketBase",
        command: "./pocketbase serve --http 0.0.0.0:8090",
        stop_command: "",
        port: 8090,
        group: "Database",
        env: &[],
        actions: &[("Superuser", "./pocketbase superuser create")],
        links: &[
            ("Admin UI", "http://localhost:8090/_/"),
            ("API Docs", "http://localhost:8090/api/"),
        ],
    },
    ServerTemplate {
        name: "MeiliSearch",
        command: "meilisearch --db-path ./meili_data",
        stop_command: "",
        port: 7700,
        group: "Database",
        env: &[("MEILI_ENV", "development")],
        actions: &[("Health", "curl http://localhost:7700/health")],
        links: &[("Health Check", "http://localhost:7700/health")],
    },
    ServerTemplate {
        name: "Elasticsearch",
        command: "./bin/elasticsearch",
        stop_command: "",
        port: 9200,
        group: "Database",
        env: &[],
        actions: &[("Cluster Health", "curl http://localhost:9200/_cluster/health")],
        links: &[
            ("Cluster Info", "http://localhost:9200"),
            ("Kibana", "http://localhost:5601"),
        ],
    },

    // --- Local AI / LLM Tools ---
    ServerTemplate {
        name: "Ollama (Local AI/LLM)",
        command: "ollama serve",
        stop_command: "",
        port: 11434,
        group: "AI/LLM",
        env: &[("OLLAMA_HOST", "0.0.0.0:11434")],
        actions: &[
            ("Pull Llama3", "ollama pull llama3"),
            ("Pull Mistral", "ollama pull mistral"),
            ("List Models", "ollama list"),
        ],
        links: &[
            ("API Tags", "http://localhost:11434/api/tags"),
            ("Open WebUI", "http://localhost:3000"),
        ],
    },
    ServerTemplate {
        name: "LiteLLM Proxy",
        command: "litellm --port 4000",
        stop_command: "",
        port: 4000,
        group: "AI/LLM",
        env: &[],
        actions: &[("Health", "curl http://localhost:4000/health")],
        links: &[("Proxy UI / Docs", "http://localhost:4000")],
    },

    // --- Developer Utilities & Infrastructure ---
    ServerTemplate {
        name: "MinIO (S3 Object Storage)",
        command: "minio server ./data --console-address :9001",
        stop_command: "",
        port: 9001,
        group: "Tools",
        env: &[
            ("MINIO_ROOT_USER", "admin"),
            ("MINIO_ROOT_PASSWORD", "password123"),
        ],
        actions: &[("Docker Run", "docker run -d --name local-minio -p 9000:9000 -p 9001:9001 minio/minio server /data --console-address :9001")],
        links: &[
            ("Console UI", "http://localhost:9001"),
            ("S3 API", "http://localhost:9000"),
        ],
    },
    ServerTemplate {
        name: "Mailpit (SMTP Testing)",
        command: "mailpit",
        stop_command: "",
        port: 8025,
        group: "Tools",
        env: &[
            ("MP_UI_BIND_ADDR", "0.0.0.0:8025"),
            ("MP_SMTP_BIND_ADDR", "0.0.0.0:1025"),
        ],
        actions: &[("Docker Run", "docker run -d --name local-mailpit -p 8025:8025 -p 1025:1025 axllent/mailpit")],
        links: &[("Webmail UI", "http://localhost:8025")],
    },
    ServerTemplate {
        name: "RabbitMQ",
        command: "rabbitmq-server",
        stop_command: "rabbitmqctl stop",
        port: 15672,
        group: "Tools",
        env: &[],
        actions: &[
            ("Status", "rabbitmqctl status"),
            ("Docker Run", "docker run -d --name local-rabbitmq -p 5672:5672 -p 15672:15672 rabbitmq:3-management"),
        ],
        links: &[("Management UI", "http://localhost:15672")],
    },
    ServerTemplate {
        name: "Docker Compose",
        command: "docker compose up",
        stop_command: "docker compose down",
        port: 8080,
        group: "Tools",
        env: &[],
        actions: &[
            ("Build & Up", "docker compose up --build"),
            ("Down", "docker compose down"),
            ("Logs", "docker compose logs -f"),
            ("Status", "docker compose ps"),
        ],
        links: &[("Localhost", "http://localhost:8080")],
    },
    ServerTemplate {
        name: "Caddy Web Server",
        command: "caddy run --config ./Caddyfile",
        stop_command: "caddy stop",
        port: 80,
        group: "Tools",
        env: &[],
        actions: &[("Reload", "caddy reload")],
        links: &[("Localhost", "http://localhost")],
    },

    // --- Frontend Frameworks ---
    ServerTemplate {
        name: "React (Vite)",
        command: "npm run dev",
        stop_command: "",
        port: 5173,
        group: "Frontend",
        env: &[],
        actions: &[("Build", "npm run build"), ("Install", "npm install")],
        links: &[("Localhost", "http://localhost:5173")],
    },
    ServerTemplate {
        name: "Vue (Vite)",
        command: "npm run dev",
        stop_command: "",
        port: 5173,
        group: "Frontend",
        env: &[],
        actions: &[("Build", "npm run build"), ("Install", "npm install")],
        links: &[("Localhost", "http://localhost:5173")],
    },
    ServerTemplate {
        name: "Next.js",
        command: "npm run dev",
        stop_command: "",
        port: 3000,
        group: "Frontend",
        env: &[],
        actions: &[("Build", "npm run build"), ("Install", "npm install")],
        links: &[("Localhost", "http://localhost:3000")],
    },
    ServerTemplate {
        name: "Nuxt",
        command: "npx nuxi dev",
        stop_command: "",
        port: 3000,
        group: "Frontend",
        env: &[],
        actions: &[("Build", "npx nuxi build"), ("Install", "npm install")],
        links: &[("Localhost", "http://localhost:3000")],
    },
    ServerTemplate {
        name: "SvelteKit",
        command: "npm run dev",
        stop_command: "",
        port: 5173,
        group: "Frontend",
        env: &[],
        actions: &[("Build", "npm run build"), ("Check", "npm run check")],
        links: &[("Localhost", "http://localhost:5173")],
    },
    ServerTemplate {
        name: "Angular",
        command: "ng serve",
        stop_command: "",
        port: 4200,
        group: "Frontend",
        env: &[],
        actions: &[("Build", "ng build"), ("Test", "ng test")],
        links: &[("Localhost", "http://localhost:4200")],
    },
    ServerTemplate {
        name: "Astro",
        command: "npm run dev",
        stop_command: "",
        port: 4321,
        group: "Frontend",
        env: &[],
        actions: &[("Build", "npm run build"), ("Check", "npx astro check")],
        links: &[("Localhost", "http://localhost:4321")],
    },
    ServerTemplate {
        name: "Storybook",
        command: "npm run storybook",
        stop_command: "",
        port: 6006,
        group: "Frontend",
        env: &[],
        actions: &[("Build Storybook", "npm run build-storybook")],
        links: &[("Storybook UI", "http://localhost:6006")],
    },

    // --- Backend Frameworks ---
    ServerTemplate {
        name: "FastAPI (Uvicorn)",
        command: "uvicorn main:app --reload --port 8000",
        stop_command: "",
        port: 8000,
        group: "Backend",
        env: &[],
        actions: &[("Install Reqs", "pip install -r requirements.txt")],
        links: &[
            ("Swagger Docs", "http://localhost:8000/docs"),
            ("ReDoc", "http://localhost:8000/redoc"),
        ],
    },
    ServerTemplate {
        name: "Flask",
        command: "flask run --port 5000 --debug",
        stop_command: "",
        port: 5000,
        group: "Backend",
        env: &[("FLASK_ENV", "development"), ("FLASK_DEBUG", "1")],
        actions: &[("Install Reqs", "pip install -r requirements.txt")],
        links: &[("Localhost", "http://localhost:5000")],
    },
    ServerTemplate {
        name: "Django",
        command: "python manage.py runserver 0.0.0.0:8000",
        stop_command: "",
        port: 8000,
        group: "Backend",
        env: &[],
        actions: &[
            ("Migrate", "python manage.py migrate"),
            ("Make Migrations", "python manage.py makemigrations"),
            ("Shell", "python manage.py shell"),
        ],
        links: &[("Admin Panel", "http://localhost:8000/admin")],
    },
    ServerTemplate {
        name: "Node / Express",
        command: "node server.js",
        stop_command: "",
        port: 3000,
        group: "Backend",
        env: &[],
        actions: &[("Install", "npm install")],
        links: &[("Localhost", "http://localhost:3000")],
    },
    ServerTemplate {
        name: "NestJS",
        command: "npm run start:dev",
        stop_command: "",
        port: 3000,
        group: "Backend",
        env: &[],
        actions: &[("Build", "npm run build"), ("Test", "npm run test")],
        links: &[
            ("Localhost", "http://localhost:3000"),
            ("Swagger Docs", "http://localhost:3000/api"),
        ],
    },
    ServerTemplate {
        name: "Spring Boot (Maven)",
        command: "./mvnw spring-boot:run",
        stop_command: "",
        port: 8080,
        group: "Backend",
        env: &[],
        actions: &[("Test", "./mvnw test"), ("Package", "./mvnw clean package")],
        links: &[
            ("Localhost", "http://localhost:8080"),
            ("Actuator Health", "http://localhost:8080/actuator/health"),
        ],
    },
    ServerTemplate {
        name: "Go (Air Live Reload)",
        command: "air",
        stop_command: "",
        port: 8080,
        group: "Backend",
        env: &[],
        actions: &[("Go Run", "go run ."), ("Go Test", "go test ./...")],
        links: &[("Localhost", "http://localhost:8080")],
    },
    ServerTemplate {
        name: "Rust (Cargo Watch)",
        command: "cargo watch -x run",
        stop_command: "",
        port: 8080,
        group: "Backend",
        env: &[("RUST_LOG", "debug")],
        actions: &[("Cargo Check", "cargo check"), ("Cargo Test", "cargo test")],
        links: &[("Localhost", "http://localhost:8080")],
    },
    ServerTemplate {
        name: "Laravel (Artisan)",
        command: "php artisan serve --port 8000",
        stop_command: "",
        port: 8000,
        group: "Backend",
        env: &[],
        actions: &[
            ("Migrate", "php artisan migrate"),
            ("Queue Work", "php artisan queue:work"),
            ("Route List", "php artisan route:list"),
        ],
        links: &[("Localhost", "http://localhost:8000")],
    },
    ServerTemplate {
        name: "Ruby on Rails",
        command: "bin/rails server -p 3000",
        stop_command: "",
        port: 3000,
        group: "Backend",
        env: &[],
        actions: &[
            ("DB Migrate", "bin/rails db:migrate"),
            ("Rails Console", "bin/rails console"),
        ],
        links: &[("Localhost", "http://localhost:3000")],
    },
    ServerTemplate {
        name: "ASP.NET Core (dotnet watch)",
        command: "dotnet watch run",
        stop_command: "",
        port: 5000,
        group: "Backend",
        env: &[("ASPNETCORE_ENVIRONMENT", "Development")],
        actions: &[("Build", "dotnet build"), ("Test", "dotnet test")],
        links: &[
            ("Localhost", "http://localhost:5000"),
            ("Swagger Docs", "http://localhost:5000/swagger"),
        ],
    },
    ServerTemplate {
        name: "Phoenix (Elixir)",
        command: "mix phx.server",
        stop_command: "",
        port: 4000,
        group: "Backend",
        env: &[],
        actions: &[
            ("Ecto Migrate", "mix ecto.migrate"),
            ("IEx Server", "iex -S mix phx.server"),
        ],
        links: &[
            ("Localhost", "http://localhost:4000"),
            ("LiveDashboard", "http://localhost:4000/dashboard"),
        ],
    },
    ServerTemplate {
        name: "Strapi CMS",
        command: "npm run develop",
        stop_command: "",
        port: 1337,
        group: "Backend",
        env: &[],
        actions: &[("Build", "npm run build"), ("Install", "npm install")],
        links: &[
            ("Admin Panel", "http://localhost:1337/admin"),
            ("API", "http://localhost:1337/api"),
        ],
    },

    // --- Mobile Frameworks ---
    ServerTemplate {
        name: "React Native (Metro)",
        command: "npx react-native start",
        stop_command: "",
        port: 8081,
        group: "Mobile",
        env: &[],
        actions: &[
            ("Android", "npx react-native run-android"),
            ("iOS", "npx react-native run-ios"),
            ("Install", "npm install"),
            ("Reset Cache", "npx react-native start --reset-cache"),
        ],
        links: &[
            ("Metro Bundler", "http://localhost:8081"),
            ("Metro Status", "http://localhost:8081/status"),
        ],
    },
    ServerTemplate {
        name: "React Native (Expo)",
        command: "npx expo start",
        stop_command: "",
        port: 8081,
        group: "Mobile",
        env: &[],
        actions: &[
            ("Android", "npx expo run:android"),
            ("iOS", "npx expo run:ios"),
            ("Web", "npx expo start --web"),
            ("Install", "npx expo install"),
        ],
        links: &[("Metro Bundler", "http://localhost:8081")],
    },
];

#[derive(Default, Clone, Copy, PartialEq, Eq, Hash)]
enum ServerFormTab {
    #[default]
    General,
    Launch,
    Advanced,
    Actions,
    Links,
}

#[derive(Default)]
pub struct AddEditModalState {
    tab: ServerFormTab,
    editing_entry: Option<usize>,
    pub open: bool,
    pub is_edit: bool,
    pub original_key: String,

    pub selected_template_idx: usize,
    pub key: String,
    pub name: String,
    pub group: String,
    pub cwd: String,
    pub command: String,
    pub stop_command: String,
    pub port_str: String,
    pub own_console: bool,
    pub auto_restart: bool,
    pub autostart: bool,
    pub env_text: String,
    pub actions: Vec<(String, String)>,
    pub links: Vec<(String, String)>,
    pub error_msg: Option<String>,

    pub server_type: String,
    pub url: String,
    pub headers: Vec<(String, String)>,

    pub paste_json_open: bool,
    pub paste_json_input: String,
    pub paste_json_msg: Option<(String, bool)>,
}

impl AddEditModalState {
    pub fn open_new(&mut self) {
        self.tab = ServerFormTab::General;
        self.editing_entry = None;
        self.open = true;
        self.is_edit = false;
        self.original_key.clear();
        self.selected_template_idx = 0;
        self.key.clear();
        self.name.clear();
        self.group = "General".to_string();
        self.cwd = ".".to_string();
        self.command.clear();
        self.stop_command.clear();
        self.port_str = "0".to_string();
        self.own_console = false;
        self.auto_restart = false;
        self.autostart = false;
        self.env_text.clear();
        self.actions.clear();
        self.links.clear();
        self.error_msg = None;
        self.server_type = "cli".to_string();
        self.url.clear();
        self.headers.clear();
        self.paste_json_open = false;
        self.paste_json_input.clear();
        self.paste_json_msg = None;
    }

    #[allow(dead_code)]
    pub fn open_import(&mut self, name: &str, port: u16, command: &str, cwd: &str) {
        self.open_new();
        self.name = name.to_string();
        self.key = name
            .to_lowercase()
            .chars()
            .map(|c| if c.is_alphanumeric() { c } else { '_' })
            .collect::<String>()
            .trim_matches('_')
            .to_string();
        if self.key.is_empty() {
            self.key = format!("port_{}", port);
        }
        self.port_str = port.to_string();
        self.command = command.to_string();
        self.cwd = if cwd.is_empty() {
            ".".to_string()
        } else {
            cwd.to_string()
        };
        self.group = "Imported".to_string();
        if port > 0 {
            self.links.push((
                "Localhost".to_string(),
                format!("http://localhost:{}", port),
            ));
        }
    }

    pub fn open_edit(&mut self, cfg: &ServerConfig) {
        self.tab = ServerFormTab::General;
        self.editing_entry = None;
        self.open = true;
        self.is_edit = true;
        self.original_key = cfg.key.clone();
        self.selected_template_idx = 0;
        self.key = cfg.key.clone();
        self.name = cfg.name.clone();
        self.group = cfg.group.clone();
        self.cwd = cfg.cwd.clone();
        self.command = cfg.command.clone();
        self.stop_command = cfg.stop_command.clone();
        self.port_str = cfg.port.to_string();
        self.own_console = cfg.own_console;
        self.auto_restart = cfg.auto_restart;
        self.autostart = cfg.autostart;

        let mut env_lines = Vec::new();
        for (k, v) in &cfg.env {
            env_lines.push(format!("{}={}", k, v));
        }
        self.env_text = env_lines.join("\n");

        self.actions = cfg
            .actions
            .iter()
            .map(|a| (a.label.clone(), a.command.clone()))
            .collect();
        self.links = cfg
            .links
            .iter()
            .map(|l| (l.label.clone(), l.url.clone()))
            .collect();
        self.error_msg = None;

        self.server_type = cfg.server_type.clone().unwrap_or_else(|| "cli".to_string());
        self.url = cfg.url.clone().unwrap_or_default();
        let mut headers: Vec<(String, String)> = cfg
            .headers
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        headers.sort_by(|a, b| a.0.cmp(&b.0));
        self.headers = headers;
        self.paste_json_open = false;
        self.paste_json_input.clear();
        self.paste_json_msg = None;
    }

    pub fn apply_template(&mut self, idx: usize) {
        if idx == 0 || idx > SERVER_TEMPLATES.len() {
            return;
        }
        let tpl = &SERVER_TEMPLATES[idx - 1];
        if self.name.trim().is_empty() {
            self.name = tpl.name.to_string();
        }
        if self.key.trim().is_empty() {
            self.key = tpl
                .name
                .to_lowercase()
                .chars()
                .map(|c| if c.is_alphanumeric() { c } else { '_' })
                .collect::<String>()
                .trim_matches('_')
                .to_string();
        }
        self.command = tpl.command.to_string();
        self.stop_command = tpl.stop_command.to_string();
        self.port_str = tpl.port.to_string();
        self.group = tpl.group.to_string();

        let env_lines: Vec<String> = tpl
            .env
            .iter()
            .map(|(k, v)| format!("{}={}", k, v))
            .collect();
        self.env_text = env_lines.join("\n");

        self.actions = tpl
            .actions
            .iter()
            .map(|(l, c)| (l.to_string(), c.to_string()))
            .collect();
        self.links = tpl
            .links
            .iter()
            .map(|(l, u)| (l.to_string(), u.to_string()))
            .collect();
    }

    #[allow(dead_code)]
    pub fn apply_json_snippet(&mut self, input: &str) -> Result<String, String> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return Err("Nothing to parse - paste some JSON first.".to_string());
        }
        if self.cwd.trim().is_empty() {
            self.cwd = ".".to_string();
        }
        let value: serde_json::Value =
            serde_json::from_str(trimmed).map_err(|e| format!("Invalid JSON: {}", e))?;
        let obj = value
            .as_object()
            .ok_or_else(|| "Expected a JSON object.".to_string())?;

        let (entry_key, entry) = if let Some(servers) = obj
            .get("servers")
            .or_else(|| obj.get("mcpServers"))
            .and_then(|v| v.as_object())
        {
            servers
                .iter()
                .next()
                .map(|(k, v)| (k.clone(), v))
                .ok_or_else(|| "The servers object is empty.".to_string())?
        } else if obj.contains_key("url") || obj.contains_key("command") || obj.contains_key("type")
        {
            let key = obj
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("custom")
                .to_string();
            (key, &value)
        } else {
            obj.iter()
                .find(|(_, v)| v.is_object())
                .map(|(k, v)| (k.clone(), v))
                .ok_or_else(|| "Could not find a server definition in the JSON.".to_string())?
        };

        let entry_obj = entry
            .as_object()
            .ok_or_else(|| "Server definition must be a JSON object.".to_string())?;

        let declared_type = entry_obj
            .get("type")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_lowercase();
        self.server_type = if declared_type.contains("http") || entry_obj.contains_key("url") {
            "http".to_string()
        } else {
            "cli".to_string()
        };

        self.key = entry_key
            .to_lowercase()
            .chars()
            .map(|c| if c.is_alphanumeric() { c } else { '_' })
            .collect::<String>()
            .trim_matches('_')
            .to_string();
        if self.key.is_empty() {
            self.key = "custom_mcp".to_string();
        }

        self.name = entry_obj
            .get("name")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| {
                entry_key
                    .split(['_', '-', '.'])
                    .filter(|s| !s.is_empty())
                    .map(|s| {
                        let mut chars = s.chars();
                        match chars.next() {
                            Some(first) => {
                                first.to_uppercase().collect::<String>() + chars.as_str()
                            }
                            None => String::new(),
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(" ")
            });

        self.url = entry_obj
            .get("url")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();

        self.headers.clear();
        if let Some(h) = entry_obj.get("headers").and_then(|v| v.as_object()) {
            for (k, v) in h {
                let val = v
                    .as_str()
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| v.to_string());
                self.headers.push((k.clone(), val));
            }
        }

        if let Some(env) = entry_obj.get("env").and_then(|v| v.as_object()) {
            let lines: Vec<String> = env
                .iter()
                .map(|(k, v)| format!("{}={}", k, v.as_str().unwrap_or("")))
                .collect();
            if !lines.is_empty() {
                self.env_text = lines.join("\n");
            }
        }

        if self.server_type == "http" {
            self.group = "MCP".to_string();
            let mut h_args = String::new();
            for (hk, hv) in &self.headers {
                if !hk.trim().is_empty() {
                    h_args.push_str(&format!(" -H \"{}: {}\"", hk.trim(), hv.trim()));
                }
            }
            self.command = format!("curl -i{} {}", h_args, self.url.trim());
            if !self.actions.iter().any(|(l, _)| l == "Test Ping") {
                self.actions
                    .push(("Test Ping".to_string(), self.command.clone()));
            }
            if !self.url.trim().is_empty() && !self.links.iter().any(|(l, _)| l == "MCP Endpoint") {
                self.links
                    .push(("MCP Endpoint".to_string(), self.url.trim().to_string()));
            }
        } else if let Some(cmd) = entry_obj.get("command").and_then(|v| v.as_str()) {
            let mut full = cmd.to_string();
            if let Some(args) = entry_obj.get("args").and_then(|v| v.as_array()) {
                for a in args.iter().filter_map(|a| a.as_str()) {
                    full.push(' ');
                    full.push_str(a);
                }
            }
            self.command = full;
        }

        self.paste_json_msg = None;
        Ok(format!(
            "Autofilled '{}' from pasted JSON. Review the fields below and save.",
            entry_key
        ))
    }

    pub fn to_server_config(&self) -> Result<ServerConfig, String> {
        let name = self.name.trim().to_string();
        let cwd = self.cwd.trim().to_string();
        let mut command = self.command.trim().to_string();

        if name.is_empty() {
            return Err("Server name is required.".to_string());
        }
        if cwd.is_empty() {
            return Err("Working directory is required.".to_string());
        }
        if self.server_type == "http" && self.url.trim().is_empty() {
            return Err("Endpoint URL is required for HTTP / MCP servers.".to_string());
        }
        if command.is_empty() {
            if self.server_type == "http" {
                let mut h_args = String::new();
                for (hk, hv) in &self.headers {
                    if !hk.trim().is_empty() {
                        h_args.push_str(&format!(" -H \"{}: {}\"", hk.trim(), hv.trim()));
                    }
                }
                command = format!("curl -i{} {}", h_args, self.url.trim());
            } else {
                return Err("Start command is required.".to_string());
            }
        }

        let key = if self.key.trim().is_empty() {
            let derived = name
                .to_lowercase()
                .chars()
                .map(|c| if c.is_alphanumeric() { c } else { '_' })
                .collect::<String>()
                .trim_matches('_')
                .to_string();
            if derived.is_empty() {
                format!("custom_{}", chrono::Local::now().timestamp())
            } else {
                derived
            }
        } else {
            self.key.trim().to_string()
        };

        let port = self.port_str.trim().parse::<u16>().unwrap_or(0);
        let group = if self.group.trim().is_empty() {
            "General".to_string()
        } else {
            self.group.trim().to_string()
        };

        // Parse environment variables
        let mut env = HashMap::new();
        for line in self.env_text.lines() {
            let line = line.trim();
            if !line.is_empty() && !line.starts_with('#') {
                if let Some((k, v)) = line.split_once('=') {
                    env.insert(k.trim().to_string(), v.trim().to_string());
                }
            }
        }

        // Actions
        let actions: Vec<CustomAction> = self
            .actions
            .iter()
            .filter(|(l, c)| !l.trim().is_empty() && !c.trim().is_empty())
            .map(|(l, c)| CustomAction {
                label: l.trim().to_string(),
                command: c.trim().to_string(),
            })
            .collect();

        // Links
        let links: Vec<CustomLink> = self
            .links
            .iter()
            .filter(|(l, u)| !l.trim().is_empty() && !u.trim().is_empty())
            .map(|(l, u)| CustomLink {
                label: l.trim().to_string(),
                url: u.trim().to_string(),
            })
            .collect();

        Ok(ServerConfig {
            key,
            name,
            cwd,
            command,
            stop_command: self.stop_command.trim().to_string(),
            port,
            group,
            own_console: self.own_console,
            auto_restart: self.auto_restart,
            autostart: self.autostart,
            env,
            actions,
            links,
            server_type: if self.server_type == "http" {
                Some("http".to_string())
            } else {
                None
            },
            url: if self.server_type == "http" && !self.url.trim().is_empty() {
                Some(self.url.trim().to_string())
            } else {
                None
            },
            headers: self
                .headers
                .iter()
                .filter(|(k, _)| !k.trim().is_empty())
                .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
                .collect::<HashMap<String, String>>(),
        })
    }
}

#[allow(dead_code)]
pub enum ModalAction {
    SaveServer(ServerConfig, Option<String>),
    DeleteServer(String),
    SaveSshHost(
        crate::config::SshRemoteHost,
        Option<String>,
        crate::remote_desktop::credentials::StagedCredentials,
    ),
    DeleteSshHost(String),
    OpenSavedDesktop {
        target: crate::config::SshRemoteHost,
        protocol: crate::remote_desktop::credentials::DesktopProtocol,
        verified_listener: Option<(u16, bool)>,
    },
    NotifyError(String),
    ExecutePaletteAction(PaletteAction),
    None,
}

#[derive(Clone, Debug)]
pub enum PaletteAction {
    StartServer(String),
    StopServer(String),
    RestartServer(String),
    SelectTab(String),
    RunAction { key: String, command: String },
    OpenLink(String),
    StartGroup(String),
    StopGroup(String),
    StartAll,
    StopAll,
    SetTheme(String),
    ToggleAppAutostart,
    ToggleServerAutostart(String),
    OpenRemoteDesktop(String, crate::remote_desktop::credentials::DesktopProtocol),
}

#[derive(Default)]
pub struct CommandPaletteState {
    pub open: bool,
    pub query: String,
    pub selected_idx: usize,
}

pub(crate) fn modal_backdrop(ctx: &Context, dialog_id: egui::Id) -> egui::Response {
    let screen = ctx.screen_rect();
    egui::Area::new(dialog_id.with("backdrop"))
        .fixed_pos(screen.min)
        .order(egui::Order::Middle)
        .show(ctx, |ui| {
            let (rect, response) = ui.allocate_exact_size(screen.size(), egui::Sense::click());
            ui.painter().rect_filled(rect, Rounding::ZERO, Color32::from_black_alpha(150));
            response
        })
        .inner
}

pub fn render_modal_titlebar(ui: &mut egui::Ui, title: &str, is_open: &mut bool) {
    // In every popup dialog, ensure inputs have clean light grey text and clearly visible hint text
    ui.visuals_mut().override_text_color = Some(Color32::from_rgb(215, 220, 230));
    ui.visuals_mut().widgets.inactive.fg_stroke =
        Stroke::new(1.0_f32, Color32::from_rgb(205, 210, 220));
    ui.visuals_mut().widgets.hovered.fg_stroke =
        Stroke::new(1.0_f32, Color32::from_rgb(230, 235, 245));
    ui.visuals_mut().widgets.active.fg_stroke =
        Stroke::new(1.0_f32, Color32::from_rgb(240, 242, 250));
    ui.visuals_mut().widgets.noninteractive.fg_stroke =
        Stroke::new(1.0_f32, Color32::from_rgb(205, 210, 220));
    ui.visuals_mut().widgets.noninteractive.weak_bg_fill = Color32::from_rgb(180, 185, 195);
    ui.visuals_mut().text_cursor.stroke = Stroke::new(1.0_f32, Color32::from_rgb(205, 210, 220));
    ui.visuals_mut().extreme_bg_color = Color32::from_rgb(22, 25, 35);

    let titlebar_height = 28.0;
    let (rect, resp) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), titlebar_height),
        egui::Sense::drag(),
    );

    // Draggable window support using layer offset
    if resp.dragged() {
        let delta = resp.drag_delta();
        let layer_id = ui.layer_id();
        let offset_id = layer_id.id.with("modal_drag_offset");
        let current_offset = ui
            .data(|d| d.get_temp::<egui::Vec2>(offset_id))
            .unwrap_or_default();
        let new_offset = current_offset + delta;
        ui.data_mut(|d| d.insert_temp(offset_id, new_offset));
        ui.ctx().request_repaint();
    }

    let painter = ui.painter();

    // 1. Left side: glowing teal/green dot + "SERVER LAUNCHER"
    let dot_center = egui::pos2(rect.min.x + 14.0, rect.center().y);
    painter.circle_filled(dot_center, 3.5, Color32::from_rgb(0, 210, 160));
    painter.text(
        egui::pos2(rect.min.x + 24.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        "SERVER LAUNCHER",
        egui::FontId::monospace(10.0),
        Color32::from_rgb(113, 118, 134),
    );

    // 2. Center: Modal title
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        title,
        egui::FontId::proportional(13.0),
        Color32::from_rgb(220, 224, 235),
    );

    // 3. Right side: [] and X buttons
    let btn_w = 28.0;
    let btn_h = 22.0;
    let close_rect = egui::Rect::from_min_size(
        egui::pos2(rect.max.x - btn_w - 6.0, rect.center().y - btn_h / 2.0),
        egui::vec2(btn_w, btn_h),
    );
    let square_rect = egui::Rect::from_min_size(
        egui::pos2(
            close_rect.min.x - btn_w - 2.0,
            rect.center().y - btn_h / 2.0,
        ),
        egui::vec2(btn_w, btn_h),
    );

    let square_resp = ui.interact(
        square_rect,
        ui.id().with("modal_square_btn"),
        egui::Sense::click(),
    );
    if square_resp.hovered() {
        painter.rect_filled(
            square_rect,
            Rounding::same(4.0),
            Color32::from_rgba_unmultiplied(255, 255, 255, 18),
        );
    }
    let sq_center = square_rect.center();
    let sq_icon_rect = egui::Rect::from_center_size(sq_center, egui::vec2(8.5, 8.5));
    painter.rect_stroke(
        sq_icon_rect,
        Rounding::ZERO,
        Stroke::new(
            1.1_f32,
            if square_resp.hovered() {
                Color32::from_rgb(220, 224, 235)
            } else {
                Color32::from_rgb(140, 146, 162)
            },
        ),
    );

    let close_resp = ui.interact(
        close_rect,
        ui.id().with("modal_close_btn"),
        egui::Sense::click(),
    );
    if close_resp.hovered() {
        painter.rect_filled(
            close_rect,
            Rounding::same(4.0),
            Color32::from_rgb(220, 53, 69),
        );
    }
    let cl_center = close_rect.center();
    let d = 4.0;
    let cl_stroke = Stroke::new(
        1.2_f32,
        if close_resp.hovered() {
            Color32::WHITE
        } else {
            Color32::from_rgb(140, 146, 162)
        },
    );
    painter.line_segment(
        [
            egui::pos2(cl_center.x - d, cl_center.y - d),
            egui::pos2(cl_center.x + d, cl_center.y + d),
        ],
        cl_stroke,
    );
    painter.line_segment(
        [
            egui::pos2(cl_center.x + d, cl_center.y - d),
            egui::pos2(cl_center.x - d, cl_center.y + d),
        ],
        cl_stroke,
    );

    if close_resp.clicked() {
        *is_open = false;
    }
}

pub fn render_add_edit_modal(
    ctx: &Context,
    state: &mut AddEditModalState,
    palette: &ThemePalette,
) -> ModalAction {
    if !state.open {
        return ModalAction::None;
    }
    if ctx.input(|input| input.key_pressed(Key::Escape)) {
        state.open = false;
        return ModalAction::None;
    }

    let title = if state.is_edit {
        "Edit Server"
    } else {
        "Add Server"
    };
    let screen = ctx.screen_rect();
    let width = 528.0_f32.min((screen.width() - 56.0).max(200.0));
    let height = 440.0_f32.min((screen.height() - 88.0).max(200.0));
    let mut window_open = state.open;
    let mut action = ModalAction::None;
    let dialog_id = egui::Id::new("add_edit_server_modal_window");
    modal_backdrop(ctx, dialog_id);
    Window::new(RichText::new(title).size(14.0).strong())
        .id(dialog_id)
        .order(egui::Order::Foreground)
        .open(&mut window_open)
        .collapsible(false)
        .resizable(false)
        .movable(true)
        .default_pos(screen.center())
        .pivot(egui::Align2::CENTER_CENTER)
        .fixed_size(egui::vec2(width, height))
        .frame(
            egui::Frame::none()
                .fill(palette.bg_main)
                .stroke(Stroke::NONE)
                .rounding(Rounding::same(14.0))
                .shadow(egui::epaint::Shadow {
                    offset: egui::vec2(0.0, 4.0),
                    blur: 16.0,
                    spread: 0.0,
                    color: Color32::from_black_alpha(120),
                })
                .inner_margin(egui::Margin::symmetric(16.0, 10.0)),
        )
        .show(ctx, |ui| {
            *ui.visuals_mut() = palette.egui_visuals();
            kit::apply_text_styles(ui);
            ui.set_width(width);
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 4.0);
            ui.spacing_mut().interact_size.y = 29.0;
            ui.spacing_mut().button_padding = egui::vec2(9.0, 4.0);
            ui.vertical_centered(|ui| {
                ui.label(
                    RichText::new(if state.is_edit {
                        "Update this server's command and launch settings."
                    } else {
                        "Choose a project and its start command. Required fields are marked *."
                    })
                    .size(11.0)
                    .color(palette.text_muted),
                );
            });
            ui.add_space(5.0);
            egui::Frame::none()
                .fill(palette.bg_card)
                .rounding(Rounding::same(12.0))
                .inner_margin(egui::Margin::same(3.0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                        let tab_width = ui.available_width() / 5.0;
                        for (tab, label, count) in [
                            (ServerFormTab::General, "General", 0),
                            (ServerFormTab::Launch, "Launch", 0),
                            (ServerFormTab::Advanced, "Advanced", 0),
                            (ServerFormTab::Actions, "Actions", state.actions.len()),
                            (ServerFormTab::Links, "Links", state.links.len()),
                        ] {
                            let active = state.tab == tab;
                            let response =
                                server_form_tab(ui, palette, tab_width, label, count, active);
                            if response.clicked() {
                                state.tab = tab;
                                state.editing_entry = None;
                            }
                        }
                    });
                });
            ui.add_space(7.0);

            let content_height = (ui.available_height() - 54.0).max(40.0);
            let (_, viewport) = ui.allocate_space(egui::vec2(width, content_height));
            let mut body = ui.new_child(
                egui::UiBuilder::new()
                    .id_salt("server_form_body")
                    .max_rect(viewport)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            body.set_clip_rect(ui.clip_rect().intersect(viewport));
            egui::ScrollArea::vertical()
                .id_salt(("server_form", state.tab))
                .auto_shrink([false, false])
                .max_width(width)
                .max_height(content_height)
                .show(&mut body, |ui| match state.tab {
                    ServerFormTab::General => render_server_general(ui, state, palette),
                    ServerFormTab::Launch => {
                        kit::card(ui, palette, crate::lucide::PLAY, "Launch options", |ui| {
                            kit::switch(
                                ui,
                                &mut state.own_console,
                                "Use an external terminal",
                                Some("Run the command in its own terminal window."),
                                palette,
                            );
                            ui.add_space(8.0);
                            kit::switch(
                                ui,
                                &mut state.auto_restart,
                                "Restart after a crash",
                                Some("Start the server again if it exits unexpectedly."),
                                palette,
                            );
                            ui.add_space(8.0);
                            kit::switch(
                                ui,
                                &mut state.autostart,
                                "Start when Server Launcher opens",
                                Some("Start this server automatically when the app launches."),
                                palette,
                            );
                        })
                    }
                    ServerFormTab::Advanced => render_server_advanced(ui, state, palette),
                    ServerFormTab::Actions | ServerFormTab::Links => {
                        let actions = state.tab == ServerFormTab::Actions;
                        let entries = if actions {
                            &mut state.actions
                        } else {
                            &mut state.links
                        };
                        render_server_entries(
                            ui,
                            entries,
                            &mut state.editing_entry,
                            actions,
                            palette,
                        );
                    }
                });

            ui.add_space(5.0);
            if let Some(error) = &state.error_msg {
                ui.add_sized(
                    [width, 13.0],
                    egui::Label::new(RichText::new(error).size(11.0).color(palette.danger))
                        .truncate()
                        .halign(egui::Align::Min),
                )
                .on_hover_text(error);
            } else {
                ui.allocate_space(egui::vec2(width, 13.0));
            }
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let label = if state.is_edit {
                        "Save changes"
                    } else {
                        "Add server"
                    };
                    let save = ui.add(
                        egui::Button::new(
                            RichText::new(label)
                                .size(12.0)
                                .strong()
                                .color(palette.accent_text),
                        )
                        .fill(palette.accent)
                        .stroke(Stroke::NONE)
                        .rounding(Rounding::same(8.0))
                        .min_size(egui::vec2(95.0, 29.0)),
                    );
                    kit::focus_ring(ui, palette, &save, save.rect, 8.0);
                    if save.clicked() {
                        match state.to_server_config() {
                            Ok(config) => {
                                let old_key = state.is_edit.then(|| state.original_key.clone());
                                action = ModalAction::SaveServer(config, old_key);
                                state.open = false;
                            }
                            Err(error) => state.error_msg = Some(error),
                        }
                    }
                    let cancel = kit::secondary_button(ui, "Cancel", palette);
                    kit::focus_ring(ui, palette, &cancel, cancel.rect, 8.0);
                    if cancel.clicked() {
                        state.open = false;
                    }
                });
            });
        });
    state.open &= window_open;
    action
}

fn server_form_tab(
    ui: &mut egui::Ui,
    palette: &ThemePalette,
    width: f32,
    label: &str,
    count: usize,
    active: bool,
) -> egui::Response {
    let color = if active {
        palette.accent_text
    } else {
        palette.text_secondary
    };
    let response = ui.add_sized(
        [width, 30.0],
        egui::Button::new("")
            .fill(if active {
                palette.accent
            } else {
                Color32::TRANSPARENT
            })
            .stroke(Stroke::NONE)
            .rounding(Rounding::same(9.0)),
    );
    let accessible_name = if count > 0 {
        format!("{label} ({count})")
    } else {
        label.to_owned()
    };
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::Button,
            ui.is_enabled(),
            active,
            &accessible_name,
        )
    });
    let painter = ui
        .painter()
        .with_clip_rect(ui.clip_rect().intersect(response.rect));
    let text = painter.layout_no_wrap(label.to_owned(), egui::FontId::proportional(11.0), color);
    let count_text =
        painter.layout_no_wrap(count.to_string(), egui::FontId::proportional(10.0), color);
    let badge_width = (count_text.size().x + 8.0).max(15.0);
    let show_badge = count > 0 && text.size().x + badge_width + 9.0 <= width;
    let group_width = text.size().x + if show_badge { badge_width + 5.0 } else { 0.0 };
    let center = response.rect.center();
    let left = center.x - group_width / 2.0;
    let label_pos = egui::pos2(left, center.y - text.size().y / 2.0);
    let label_right = left + text.size().x;
    painter.galley(label_pos, text, color);
    if show_badge {
        let badge = egui::Rect::from_center_size(
            egui::pos2(label_right + 5.0 + badge_width / 2.0, center.y),
            egui::vec2(badge_width, 15.0),
        );
        let fill = if active {
            Color32::from_white_alpha(36)
        } else {
            palette.bg_button
        };
        painter.rect_filled(badge, 8.0, fill);
        painter.galley(badge.center() - count_text.size() / 2.0, count_text, color);
    }
    kit::focus_ring(ui, palette, &response, response.rect, 9.0);
    response.on_hover_text(accessible_name)
}

fn render_server_general(ui: &mut egui::Ui, state: &mut AddEditModalState, palette: &ThemePalette) {
    if !state.is_edit {
        kit::card_frame(palette)
            .inner_margin(egui::Margin::symmetric(12.0, 8.0))
            .show(ui, |ui| {
                let compact = ui.available_width() < 300.0;
                let labels = |ui: &mut egui::Ui| {
                    ui.label(RichText::new("Template").size(11.0).strong());
                    ui.label(
                        RichText::new("Optional")
                            .size(11.0)
                            .color(palette.text_muted),
                    );
                };
                if compact {
                    ui.horizontal(labels);
                }
                ui.horizontal(|ui| {
                    if !compact {
                        labels(ui);
                    }
                    render_server_template_controls(ui, state, palette);
                });
            });
        ui.add_space(7.0);
    }

    kit::card(ui, palette, crate::lucide::SERVER, "Server details", |ui| {
        ui.spacing_mut().item_spacing.y = 3.0;
        kit::two_fields(
            ui,
            |ui| {
                kit::field_label(ui, "Server name", true, palette);
                kit::text_field(ui, &mut state.name, "e.g. Frontend app", false, palette);
            },
            |ui| {
                kit::field_label(ui, "Group", false, palette);
                kit::text_field(ui, &mut state.group, "General", false, palette);
            },
        );
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new("Quick groups")
                    .size(11.0)
                    .color(palette.text_muted),
            );
            for preset in ["Frontend", "Backend", "DB", "General"] {
                let active = state.group == preset;
                let button = egui::Button::new(RichText::new(preset).size(11.0).color(if active {
                    palette.info
                } else {
                    palette.text_secondary
                }))
                .fill(if active {
                    palette.info_subtle
                } else {
                    palette.bg_button
                })
                .stroke(Stroke::NONE)
                .rounding(Rounding::same(999.0));
                if ui.add(button).clicked() {
                    state.group = preset.to_owned();
                }
            }
        });

        ui.add_space(4.0);
        kit::field_label(ui, "Working directory", true, palette);
        ui.horizontal(|ui| {
            let input_width = (ui.available_width() - 84.0 - ui.spacing().item_spacing.x).max(80.0);
            ui.allocate_ui_with_layout(
                egui::vec2(input_width, 29.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(input_width);
                    let hint = if cfg!(windows) {
                        r"C:\Projects\my-app"
                    } else {
                        "/home/you/my-app"
                    };
                    server_code_field(ui, &mut state.cwd, hint, palette);
                },
            );
            if kit::secondary_button(ui, format!("{} Browse", crate::lucide::FOLDER), palette)
                .clicked()
            {
                if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                    state.cwd = folder.to_string_lossy().into_owned();
                }
            }
        });
        kit::hint(
            ui,
            palette,
            "Folder where the command runs. Use . for the current directory.",
        );

        ui.add_space(4.0);
        ui.horizontal_top(|ui| {
            let port_width = (ui.available_width() * 0.24).max(80.0);
            let command_width =
                (ui.available_width() - port_width - ui.spacing().item_spacing.x).max(80.0);
            ui.allocate_ui_with_layout(
                egui::vec2(command_width, 0.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(command_width);
                    kit::field_label(ui, "Start command", true, palette);
                    server_code_field(ui, &mut state.command, "npm run dev", palette);
                },
            );
            ui.vertical(|ui| {
                ui.set_width(port_width);
                kit::field_label(ui, "Port", false, palette);
                kit::text_field(ui, &mut state.port_str, "0", false, palette);
            });
        });
        kit::hint(ui, palette, "Port is optional · 0 disables port monitoring");
    });
}

fn render_server_template_controls(
    ui: &mut egui::Ui,
    state: &mut AddEditModalState,
    palette: &ThemePalette,
) {
    let apply_size = egui::vec2(72.0, 29.0);
    let combo_width = (ui.available_width() - apply_size.x - ui.spacing().item_spacing.x).max(40.0);
    let selected = state
        .selected_template_idx
        .checked_sub(1)
        .and_then(|index| SERVER_TEMPLATES.get(index))
        .map_or("Custom server", |template| template.name);
    ui.allocate_ui_with_layout(
        egui::vec2(combo_width, apply_size.y),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            let widgets = &mut ui.visuals_mut().widgets;
            for visuals in [
                &mut widgets.inactive,
                &mut widgets.hovered,
                &mut widgets.active,
                &mut widgets.open,
            ] {
                visuals.weak_bg_fill = palette.bg_button;
                visuals.rounding = Rounding::same(9.0);
                visuals.bg_stroke = Stroke::NONE;
            }
            let dropdown = egui::ComboBox::from_id_salt("template_select")
                .selected_text(selected)
                .width(combo_width)
                .truncate()
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut state.selected_template_idx, 0, "Custom server");
                    for (index, template) in SERVER_TEMPLATES.iter().enumerate() {
                        ui.selectable_value(
                            &mut state.selected_template_idx,
                            index + 1,
                            template.name,
                        );
                    }
                });
            kit::focus_ring(ui, palette, &dropdown.response, dropdown.response.rect, 9.0);
        },
    );
    let enabled = state.selected_template_idx != 0;
    let apply = ui.add_enabled(
        enabled,
        egui::Button::new(RichText::new("Apply").color(if enabled {
            palette.text_primary
        } else {
            palette.text_muted
        }))
        .fill(palette.bg_button)
        .stroke(Stroke::NONE)
        .rounding(Rounding::same(9.0))
        .min_size(apply_size)
        .wrap_mode(egui::TextWrapMode::Extend),
    );
    kit::focus_ring(ui, palette, &apply, apply.rect, 9.0);
    if apply.clicked() {
        state.apply_template(state.selected_template_idx);
    }
}

fn server_code_field(
    ui: &mut egui::Ui,
    value: &mut String,
    hint: &str,
    palette: &ThemePalette,
) -> egui::Response {
    ui.scope(|ui| {
        let font = egui::TextStyle::Monospace.resolve(ui.style());
        ui.style_mut().override_font_id = Some(font);
        kit::text_field(ui, value, hint, false, palette)
    })
    .inner
}

fn render_server_advanced(
    ui: &mut egui::Ui,
    state: &mut AddEditModalState,
    palette: &ThemePalette,
) {
    kit::card(
        ui,
        palette,
        crate::lucide::SLIDERS,
        "Advanced settings",
        |ui| {
            kit::field_label(ui, "Identifier (optional)", false, palette);
            ui.add_enabled_ui(!state.is_edit, |ui| {
                kit::text_field(
                    ui,
                    &mut state.key,
                    "Generated from the name if empty",
                    false,
                    palette,
                );
            })
            .response
            .on_hover_text("Existing server identifiers cannot be changed here.");
            ui.add_space(8.0);
            kit::field_label(ui, "Stop command (optional)", false, palette);
            server_code_field(
                ui,
                &mut state.stop_command,
                "Leave empty to stop the process directly",
                palette,
            );
            ui.add_space(8.0);
            kit::field_label(ui, "Environment variables", false, palette);
            egui::Frame::none()
                .fill(palette.bg_input)
                .rounding(Rounding::same(9.0))
                .inner_margin(egui::Margin::symmetric(12.0, 6.0))
                .show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut state.env_text)
                            .frame(false)
                            .clip_text(true)
                            .font(egui::TextStyle::Monospace)
                            .hint_text(
                                RichText::new("KEY=VALUE\nOne variable per line")
                                    .color(palette.text_muted),
                            )
                            .desired_rows(5)
                            .desired_width(ui.available_width()),
                    );
                });
        },
    );
}

fn render_server_entries(
    ui: &mut egui::Ui,
    entries: &mut Vec<(String, String)>,
    editing: &mut Option<usize>,
    actions: bool,
    palette: &ThemePalette,
) {
    let (title, singular, icon, description, placeholder) = if actions {
        (
            "Actions",
            "action",
            crate::lucide::ZAP,
            "Commands run in this server's working directory.",
            "npm run build",
        )
    } else {
        (
            "Links",
            "link",
            crate::lucide::EXTERNAL_LINK,
            "Quick links shown on this server.",
            "http://localhost:3000",
        )
    };
    kit::card(
        ui,
        palette,
        icon,
        &format!("{title}  {}", entries.len()),
        |ui| {
            ui.label(
                RichText::new(description)
                    .size(11.0)
                    .color(palette.text_muted),
            );
            ui.add_space(6.0);
            let mut remove = None;
            for (index, (label, value)) in entries.iter_mut().enumerate() {
                ui.push_id(index, |ui| {
                    egui::Frame::none()
                        .fill(palette.bg_main)
                        .rounding(Rounding::same(10.0))
                        .inner_margin(egui::Margin::same(9.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            if *editing == Some(index) {
                                kit::field_label(ui, "Label", false, palette);
                                kit::text_field(ui, label, "Label", false, palette);
                                kit::field_label(
                                    ui,
                                    if actions { "Command" } else { "URL" },
                                    false,
                                    palette,
                                );
                                server_code_field(ui, value, placeholder, palette);
                                if kit::secondary_button(ui, "Done", palette).clicked() {
                                    *editing = None;
                                }
                            } else {
                                ui.horizontal(|ui| {
                                    let (rect, _) = ui.allocate_exact_size(
                                        egui::Vec2::splat(28.0),
                                        egui::Sense::hover(),
                                    );
                                    let (fill, color) = if actions {
                                        (palette.warning_subtle, palette.warning)
                                    } else {
                                        (palette.info_subtle, palette.info)
                                    };
                                    ui.painter().rect_filled(rect, 8.0, fill);
                                    ui.painter().text(
                                        rect.center(),
                                        egui::Align2::CENTER_CENTER,
                                        icon,
                                        egui::FontId::proportional(13.0),
                                        color,
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            for (glyph, caption, color) in [
                                                (crate::lucide::TRASH, "Remove", palette.danger),
                                                (crate::lucide::PENCIL, "Edit", palette.text_muted),
                                            ] {
                                                let tooltip = format!("{caption} {singular}");
                                                let button = ui.add_sized(
                                                    [23.0, 26.0],
                                                    egui::Button::new(
                                                        RichText::new(glyph)
                                                            .size(13.0)
                                                            .color(color),
                                                    )
                                                    .frame(false),
                                                );
                                                button.widget_info(|| {
                                                    egui::WidgetInfo::labeled(
                                                        egui::WidgetType::Button,
                                                        ui.is_enabled(),
                                                        &tooltip,
                                                    )
                                                });
                                                kit::focus_ring(
                                                    ui,
                                                    palette,
                                                    &button,
                                                    button.rect,
                                                    6.0,
                                                );
                                                if button.on_hover_text(tooltip).clicked() {
                                                    if caption == "Remove" {
                                                        remove = Some(index);
                                                    } else {
                                                        *editing = Some(index);
                                                    }
                                                }
                                            }
                                            ui.with_layout(
                                                egui::Layout::top_down(egui::Align::Min),
                                                |ui| {
                                                    ui.spacing_mut().item_spacing.y = 2.0;
                                                    let title = if label.is_empty() {
                                                        "Untitled"
                                                    } else {
                                                        label.as_str()
                                                    };
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(title)
                                                                .size(11.0)
                                                                .strong(),
                                                        )
                                                        .truncate(),
                                                    )
                                                    .on_hover_text(title);
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(value.as_str())
                                                                .monospace()
                                                                .color(palette.text_muted),
                                                        )
                                                        .truncate(),
                                                    )
                                                    .on_hover_text(value.as_str());
                                                },
                                            );
                                        },
                                    );
                                });
                            }
                        });
                });
            }
            if let Some(index) = remove {
                entries.remove(index);
                *editing = None;
            }
            if ui
                .add_sized(
                    [ui.available_width(), 32.0],
                    egui::Button::new(
                        RichText::new(format!("{} Add {singular}", crate::lucide::PLUS)).size(11.0),
                    )
                    .fill(palette.bg_button)
                    .stroke(Stroke::NONE)
                    .rounding(Rounding::same(9.0)),
                )
                .clicked()
            {
                *editing = Some(entries.len());
                entries.push((String::new(), String::new()));
            }
        },
    );
}

pub fn render_command_palette(
    ctx: &Context,
    state: &mut CommandPaletteState,
    items: &[(String, PaletteAction)],
    palette: &ThemePalette,
) -> ModalAction {
    if !state.open {
        return ModalAction::None;
    }

    let mut action = ModalAction::None;

    // Filter items
    let q = state.query.to_lowercase();
    let tokens: Vec<&str> = q.split_whitespace().collect();
    let filtered: Vec<_> = items
        .iter()
        .filter(|(label, _)| {
            let l_lower = label.to_lowercase();
            tokens.iter().all(|tok| l_lower.contains(tok))
        })
        .collect();

    state.selected_idx = state.selected_idx.min(filtered.len().saturating_sub(1));

    // Key navigation
    if ctx.input(|i| i.key_pressed(Key::Escape)) {
        state.open = false;
        return ModalAction::None;
    }

    if ctx.input(|i| i.key_pressed(Key::ArrowDown)) && !filtered.is_empty() {
        state.selected_idx = (state.selected_idx + 1) % filtered.len();
    }
    if ctx.input(|i| i.key_pressed(Key::ArrowUp)) && !filtered.is_empty() {
        state.selected_idx = if state.selected_idx == 0 {
            filtered.len() - 1
        } else {
            state.selected_idx - 1
        };
    }

    if ctx.input(|i| i.key_pressed(Key::Enter)) && !filtered.is_empty() {
        let idx = state.selected_idx.min(filtered.len() - 1);
        action = ModalAction::ExecutePaletteAction(filtered[idx].1.clone());
        state.open = false;
        return action;
    }

    let screen = ctx.screen_rect();
    let modal_w = 540.0_f32.min(screen.width() - 40.0).max(360.0);
    let max_h = (screen.height() - 100.0).max(300.0);

    let mut is_open = state.open;
    Window::new("Quick Launch")
        .title_bar(false)
        .open(&mut is_open)
        .collapsible(false)
        .resizable(false)
        .min_width(modal_w)
        .max_width(modal_w)
        .anchor(egui::Align2::CENTER_TOP, [0.0, 70.0])
        .default_height(400.0)
        .max_height(max_h)
        .frame(
            egui::Frame::none()
                .fill(palette.bg_card)
                .rounding(14.0)
                .inner_margin(14.0)
                .shadow(egui::epaint::Shadow {
                    offset: egui::vec2(0.0, 4.0),
                    blur: 16.0,
                    spread: 0.0,
                    color: Color32::from_black_alpha(120),
                }),
        )
        .show(ctx, |ui| {
            *ui.visuals_mut() = palette.egui_visuals();
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.visuals_mut().extreme_bg_color = palette.bg_input;

            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("{} Quick Launch", crate::lucide::ZAP))
                        .size(14.0)
                        .strong()
                        .color(palette.text_primary),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .button(
                            RichText::new(crate::lucide::X)
                                .size(12.0)
                                .color(palette.text_secondary),
                        )
                        .clicked()
                    {
                        state.open = false;
                    }
                    ui.label(
                        RichText::new("Esc to close")
                            .size(10.5)
                            .color(palette.text_muted),
                    );
                });
            });

            ui.add_space(8.0);

            let res = ui.add(
                egui::TextEdit::singleline(&mut state.query)
                    .hint_text(
                        RichText::new("Search servers, actions, groups, or links…")
                            .color(palette.text_muted),
                    )
                    .font(egui::FontId::proportional(12.0))
                    .margin(egui::vec2(8.0, 6.0))
                    .desired_width(f32::INFINITY),
            );
            res.request_focus();

            ui.add_space(8.0);
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .max_height(280.0)
                .show(ui, |ui| {
                    if filtered.is_empty() {
                        ui.add_space(10.0);
                        ui.label(RichText::new("No matching actions").weak());
                    } else {
                        for (i, (label, act)) in filtered.iter().enumerate() {
                            let selected = i == state.selected_idx;
                            let text = RichText::new(label).size(12.0).color(if selected {
                                palette.accent_text
                            } else {
                                palette.text_secondary
                            });
                            let row = egui::Button::new(text)
                                .fill(if selected {
                                    palette.accent
                                } else {
                                    palette.bg_card
                                })
                                .stroke(Stroke::NONE)
                                .rounding(8.0)
                                .wrap_mode(egui::TextWrapMode::Truncate);
                            let width = ui.available_width();
                            let resp = ui
                                .with_layout(
                                    egui::Layout::top_down_justified(egui::Align::Min),
                                    |ui| ui.add_sized([width, 27.0], row),
                                )
                                .inner
                                .hover_tip(label);
                            if selected
                                && ui.input(|i| {
                                    i.key_pressed(Key::ArrowDown) || i.key_pressed(Key::ArrowUp)
                                })
                            {
                                resp.scroll_to_me(None);
                            }
                            if resp.clicked() {
                                action = ModalAction::ExecutePaletteAction((*act).clone());
                                state.open = false;
                            }
                        }
                    }
                });

            ui.add_space(8.0);
            ui.separator();
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Type to filter • Up/Down navigate • Enter select")
                        .size(10.0)
                        .color(palette.text_muted),
                );
            });
        });

    if !is_open {
        state.open = false;
    }
    action
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum RemotePcTab {
    #[default]
    General,
    Ssh,
    Rdp,
    Vnc,
}

#[derive(Default)]
pub struct SshHostModalState {
    tab: RemotePcTab,
    scroll_to_top: bool,
    vnc_advanced_open: bool,
    vnc_notes_open: bool,
    vnc_port_text: String,
    rdp_probe: crate::remote_desktop::probe::ProbeControl,
    vnc_probe: crate::remote_desktop::probe::ProbeControl,
    server_detection: crate::remote_desktop::probe::ServerDetection,
    rdp_password: crate::remote_desktop::editor::PasswordDraft,
    vnc_password: crate::remote_desktop::editor::PasswordDraft,
    pending_save: Option<std::sync::mpsc::Receiver<RemotePcSaveResult>>,
    saved_host: Option<crate::config::SshRemoteHost>,
    pub open: bool,
    pub is_edit: bool,
    pub editing_id: Option<String>,
    pub name: String,
    pub host: String,
    pub port_str: String,
    pub user: String,
    pub key_path: String,
    pub password: String,
    pub show_password: bool,
    pub remote_cwd: String,
    pub test_result: Option<Result<String, String>>,
    pending_test: Option<std::sync::mpsc::Receiver<Result<String, String>>>,
    pub use_agent: bool,
    pub strict_host_key: bool,
    ssh_credential_ref: Option<String>,
    rdp: Option<crate::remote_desktop::profile::RdpProfile>,
    vnc: Option<crate::remote_desktop::profile::VncProfile>,
}

type RemotePcSaveResult = Result<
    (
        crate::config::SshRemoteHost,
        crate::remote_desktop::credentials::StagedCredentials,
    ),
    String,
>;

impl SshHostModalState {
    fn remote_detection_host(&self) -> crate::config::SshRemoteHost {
        let mut vnc = self.vnc.clone();
        if let (Some(profile), Some(port)) = (
            vnc.as_mut(),
            crate::remote_desktop::editor::vnc_port(&self.vnc_port_text, &self.host),
        ) {
            profile.port = port;
        }
        crate::config::SshRemoteHost {
            id: self
                .editing_id
                .clone()
                .unwrap_or_else(|| "remote-probe".into()),
            name: self.name.clone(),
            host: self.host.clone(),
            port: self.port_str.parse().unwrap_or(22),
            user: self.user.clone(),
            key_path: self.key_path.clone(),
            password: self.password.clone(),
            credential_ref: self.ssh_credential_ref.clone(),
            remote_cwd: self.remote_cwd.clone(),
            use_agent: self.use_agent,
            strict_host_key: self.strict_host_key,
            rdp: self.rdp.clone(),
            vnc,
        }
    }

    fn host_for_save(&self) -> crate::config::SshRemoteHost {
        let mut host = self.remote_detection_host();
        host.host = self.host.trim().to_owned();
        host.name = if self.name.trim().is_empty() {
            host.host.clone()
        } else {
            self.name.trim().to_owned()
        };
        host.port = self.port_str.trim().parse().unwrap_or(22);
        host.user = if self.user.trim().is_empty() {
            "ubuntu".to_owned()
        } else {
            self.user.trim().to_owned()
        };
        host.key_path = self.key_path.trim().to_owned();
        host.password = self.password.trim().to_owned();
        host.remote_cwd = self.remote_cwd.trim().to_owned();
        host
    }

    fn has_changes(&self, draft: &crate::config::SshRemoteHost) -> bool {
        self.saved_host.as_ref() != Some(draft)
            || !self.rdp_password.value.is_empty()
            || !self.vnc_password.value.is_empty()
    }

    fn open_saved_desktop(
        &self,
        protocol: crate::remote_desktop::credentials::DesktopProtocol,
        verified_listener: Option<(u16, bool)>,
    ) -> ModalAction {
        let mut target = self.remote_detection_host();
        target.password.clear();
        ModalAction::OpenSavedDesktop { target, protocol, verified_listener }
    }

    pub(crate) fn report_desktop_sign_in_error(&mut self, message: Option<String>) {
        self.server_detection.report_desktop_sign_in_error(message);
    }

    pub(crate) fn refresh_saved_profiles(&mut self, host: &crate::config::SshRemoteHost) {
        self.rdp.clone_from(&host.rdp);
        self.vnc.clone_from(&host.vnc);
        self.ssh_credential_ref.clone_from(&host.credential_ref);
        if self.is_edit && self.editing_id.as_deref() == Some(host.id.as_str()) {
            self.saved_host = Some(host.clone());
        }
    }

    pub(crate) fn clear_desktop_passwords(&mut self) {
        self.pending_save = None;
        self.rdp_password = Default::default();
        self.vnc_password = Default::default();
    }

    fn save_desktop_passwords(&mut self, mut host: crate::config::SshRemoteHost, ctx: &Context) {
        use crate::remote_desktop::credentials::{DesktopProtocol, StagedCredentials};
        let rdp = self.rdp_password.value.clone();
        let vnc = self.vnc_password.value.clone();
        let (sender, receiver) = std::sync::mpsc::channel();
        self.pending_save = Some(receiver);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let mut staged = StagedCredentials::default();
            let result = (|| {
                staged
                    .stage(&mut host, DesktopProtocol::Rdp, rdp)
                    .map_err(|error| format!("RDP password: {error}"))?;
                staged
                    .stage(&mut host, DesktopProtocol::Vnc, vnc)
                    .map_err(|error| format!("VNC password: {error}"))?;
                Ok((host, staged))
            })();
            let _ = sender.send(result);
            ctx.request_repaint();
        });
    }

    pub fn open_add(&mut self) {
        self.tab = RemotePcTab::General;
        self.rdp_probe = Default::default();
        self.scroll_to_top = true;
        self.vnc_advanced_open = true;
        self.vnc_notes_open = true;
        self.vnc_probe = Default::default();
        self.server_detection = Default::default();
        self.clear_desktop_passwords();
        self.open = true;
        self.is_edit = false;
        self.saved_host = None;
        self.editing_id = None;
        self.name = String::new();
        self.host = String::new();
        self.port_str = "22".to_string();
        self.user = "ubuntu".to_string();
        self.key_path = String::new();
        self.password = String::new();
        self.show_password = false;
        self.remote_cwd = String::new();
        self.test_result = None;
        self.pending_test = None;
        self.use_agent = true;
        self.strict_host_key = false;
        self.ssh_credential_ref = None;
        self.rdp = None;
        self.vnc = None;
        self.vnc_port_text = DEFAULT_VNC_PORT.to_string();
    }

    pub(crate) fn open_desktop(
        &mut self,
        host: &crate::config::SshRemoteHost,
        protocol: crate::remote_desktop::credentials::DesktopProtocol,
    ) {
        use crate::remote_desktop::credentials::DesktopProtocol;
        self.open_edit(host);
        self.tab = match protocol {
            DesktopProtocol::Rdp => RemotePcTab::Rdp,
            DesktopProtocol::Vnc => RemotePcTab::Vnc,
        };
        self.scroll_to_top = true;
    }

    pub fn open_edit(&mut self, h: &crate::config::SshRemoteHost) {
        self.tab = RemotePcTab::General;
        self.rdp_probe = Default::default();
        self.scroll_to_top = true;
        self.vnc_advanced_open = true;
        self.vnc_notes_open = true;
        self.vnc_probe = Default::default();
        self.server_detection = Default::default();
        self.clear_desktop_passwords();
        self.open = true;
        self.is_edit = true;
        self.editing_id = Some(h.id.clone());
        self.name = h.name.clone();
        self.host = h.host.clone();
        self.port_str = h.port.to_string();
        self.user = h.user.clone();
        self.key_path = h.key_path.clone();
        self.password = h.password.clone();
        self.show_password = false;
        self.remote_cwd = h.remote_cwd.clone();
        self.test_result = None;
        self.pending_test = None;
        self.use_agent = h.use_agent;
        self.strict_host_key = h.strict_host_key;
        self.ssh_credential_ref = h.credential_ref.clone();
        self.rdp = h.rdp.clone();
        self.vnc = h.vnc.clone();
        self.vnc_port_text = h
            .vnc
            .as_ref()
            .map_or(DEFAULT_VNC_PORT, |profile| profile.port)
            .to_string();
        self.saved_host = Some(self.host_for_save());
    }
}

pub fn render_ssh_host_modal(
    ctx: &Context,
    state: &mut SshHostModalState,
    palette: &ThemePalette,
    timeout_seconds: u32,
    desktop_defaults: &crate::config::RemoteDesktopSettings,
    config_path: &std::path::Path,
) -> ModalAction {
    if !state.open
        && (state.server_detection.action_running() || state.server_detection.dialog_open())
    {
        state.open = true;
    }
    if !state.open {
        state.pending_test = None;
        state.clear_desktop_passwords();
        return ModalAction::None;
    }

    if ctx.input(|i| i.key_pressed(Key::Escape))
        && !state.server_detection.action_running()
        && !state.server_detection.dialog_open()
    {
        state.open = false;
        state.pending_test = None;
        state.clear_desktop_passwords();
        return ModalAction::None;
    }

    if let Some(receiver) = &state.pending_test {
        use std::sync::mpsc::TryRecvError;
        state.test_result = match receiver.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Disconnected) => {
                Some(Err("SSH connection test ended unexpectedly.".into()))
            }
            Err(TryRecvError::Empty) => None,
        };
        if state.test_result.is_some() {
            state.pending_test = None;
        }
    }
    if let Some(receiver) = &state.pending_save {
        use std::sync::mpsc::TryRecvError;
        match receiver.try_recv() {
            Ok(Ok((host, staged))) => {
                state.open = state.is_edit;
                state.pending_save = None;
                return ModalAction::SaveSshHost(host, state.editing_id.clone(), staged);
            }
            Ok(Err(error)) => {
                state.pending_save = None;
                return ModalAction::NotifyError(format!("Save failed: {error}"));
            }
            Err(TryRecvError::Disconnected) => {
                state.pending_save = None;
                return ModalAction::NotifyError("The save operation ended unexpectedly.".into());
            }
            Err(TryRecvError::Empty) => {}
        }
    }

    let saving = state.pending_save.is_some();
    let testing = state.pending_test.is_some();
    let parent_locked =
        state.server_detection.action_running() || state.server_detection.dialog_open();

    let mut action = ModalAction::None;
    let mut validation_error = None;
    let title = if state.is_edit {
        "Edit Remote PC"
    } else {
        "Add Remote PC"
    };

    let screen = ctx.screen_rect();
    let side_margin = 16.0;
    let modal_w = 470.0_f32.min((screen.width() - 2.0 * side_margin - 24.0).max(160.0));
    let max_h = 440.0_f32.min((screen.height() - 60.0).max(200.0));
    let mut window_open = state.open;
    let mut is_open = state.open;

    let dialog_id = egui::Id::new("add_edit_ssh_host_modal_window");
    modal_backdrop(ctx, dialog_id);
    Window::new(RichText::new(title).size(14.0).strong())
        .id(dialog_id)
        .order(if parent_locked {
            egui::Order::Middle
        } else {
            egui::Order::Foreground
        })
        .open(&mut window_open)
        .collapsible(false)
        .resizable(false)
        .movable(true)
        .min_width(modal_w)
        .max_width(modal_w)
        .min_height(max_h)
        .max_height(max_h)
        .default_pos(screen.center())
        .pivot(egui::Align2::CENTER_CENTER)
        .fixed_size(egui::vec2(modal_w, max_h))
        .frame(
            egui::Frame::none()
                .fill(palette.bg_main)
                .stroke(Stroke::NONE)
                .rounding(Rounding::same(14.0))
                .shadow(egui::epaint::Shadow {
                    offset: egui::vec2(0.0, 4.0),
                    blur: 16.0,
                    spread: 0.0,
                    color: Color32::from_black_alpha(120),
                })
                .inner_margin(egui::Margin::same(side_margin)),
        )
        .show(ctx, |ui| {
            *ui.visuals_mut() = palette.egui_visuals();
            kit::apply_text_styles(ui);
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 5.0);
            ui.spacing_mut().interact_size.y = 29.0;
            ui.spacing_mut().button_padding = egui::vec2(9.0, 4.0);
            ui.visuals_mut().widgets.inactive.bg_stroke = Stroke::NONE;
            ui.visuals_mut().widgets.hovered.bg_stroke = Stroke::NONE;
            ui.visuals_mut().widgets.active.bg_stroke = Stroke::NONE;
            ui.visuals_mut().widgets.inactive.rounding = Rounding::same(9.0);
            ui.visuals_mut().widgets.hovered.rounding = Rounding::same(9.0);
            ui.visuals_mut().widgets.active.rounding = Rounding::same(9.0);
            let column_width = modal_w;
            ui.set_width(column_width);
            ui.set_min_width(column_width);
            ui.set_max_width(column_width);

            let total_height = ui.available_height();
            let tab_height = 36.0;
            let footer_height = 58.0;
            let content_height = (total_height - tab_height - footer_height).max(80.0);

            ui.vertical(|ui| {
                ui.add_space(4.0);

                // Pinned segmented tab row.
                egui::Frame::none()
                    .fill(palette.bg_card)
                    .rounding(Rounding::same(12.0))
                    .stroke(Stroke::NONE)
                    .inner_margin(egui::Margin::symmetric(3.0, 3.0))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                        ui.set_width(column_width - 6.0);
                        ui.horizontal(|ui| {
                            let tab_width = ui.available_width() / 4.0;
                            let detection_host = state.remote_detection_host();
                            for (tab, label) in [
                                (RemotePcTab::General, "General"),
                                (RemotePcTab::Ssh, "SSH"),
                                (RemotePcTab::Rdp, "RDP"),
                                (RemotePcTab::Vnc, "VNC"),
                            ] {
                                let active = state.tab == tab;
                                let label = if active {
                                    RichText::new(label).size(11.0).strong().color(palette.accent_text)
                                } else {
                                    RichText::new(label).size(11.0).color(palette.text_secondary)
                                };
                                let response = ui.add(
                                    egui::Button::new(label)
                                    .fill(if active {
                                        palette.accent
                                    } else {
                                        Color32::TRANSPARENT
                                    })
                                    .stroke(Stroke::NONE)
                                    .rounding(Rounding::same(9.0))
                                    .min_size(egui::vec2(tab_width, 30.0)),
                                );
                                if response.clicked() {
                                    state.tab = tab;
                                    state.scroll_to_top = true;
                                    ctx.request_repaint();
                                }
                                let protocol = match tab {
                                    RemotePcTab::Rdp => Some(
                                        crate::remote_desktop::credentials::DesktopProtocol::Rdp,
                                    ),
                                    RemotePcTab::Vnc => Some(
                                        crate::remote_desktop::credentials::DesktopProtocol::Vnc,
                                    ),
                                    _ => None,
                                };
                                if let Some(indicator) = protocol.and_then(|protocol| {
                                    state.server_detection.indicator(&detection_host, protocol)
                                }) {
                                    let color = match indicator {
                                        "●" => palette.success,
                                        "◐" => palette.warning,
                                        "!" => palette.danger,
                                        _ => palette.text_muted,
                                    };
                                    ui.painter().circle_filled(
                                        response.rect.right_top()
                                            + egui::vec2(-8.0, 6.0),
                                        3.0,
                                        color,
                                    );
                                }
                                kit::focus_ring(ui, palette, &response, response.rect, 9.0);
                            }
                        });
                    });

                ui.add_space(8.0);

                // Pinned content viewport: the only scrolling region.
                let viewport_rect = egui::Rect::from_min_size(
                    egui::pos2(ui.cursor().left() - side_margin, ui.cursor().top()),
                    egui::vec2(column_width + 2.0 * side_margin, content_height),
                );
                let content_clip = ui.clip_rect();
                ui.set_clip_rect(content_clip.expand2(egui::vec2(side_margin, 0.0)));
                let mut scroll_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(viewport_rect)
                        .layout(egui::Layout::top_down(egui::Align::Min)),
                );
                scroll_ui.set_clip_rect(ui.clip_rect().intersect(viewport_rect));
                let content_width = column_width;
                let reset_scroll = state.scroll_to_top;
                state.scroll_to_top = false;
                let mut scroll = egui::ScrollArea::vertical()
                    .id_salt("edit_remote_pc_content")
                    .scroll(egui::Vec2b::new(false, true))
                    .scroll_bar_visibility(
                        egui::containers::scroll_area::ScrollBarVisibility::AlwaysHidden,
                    )
                    .auto_shrink([false, false])
                    .max_height(content_height)
                    .min_scrolled_height(content_height);
                if reset_scroll {
                    scroll = scroll.vertical_scroll_offset(0.0);
                }
                let output = scroll.show(&mut scroll_ui, |ui| {
                            ui.set_width(column_width + 2.0 * side_margin);
                            ui.set_min_width(column_width + 2.0 * side_margin);
                            ui.set_max_width(column_width + 2.0 * side_margin);
                            ui.horizontal(|ui| {
                                ui.add_space(side_margin);
                                ui.allocate_ui_with_layout(
                                    egui::vec2(content_width, 0.0),
                                    egui::Layout::top_down(egui::Align::Min),
                                    |ui| {
                            ui.set_width(content_width);
                            ui.set_min_width(content_width);
                            ui.set_max_width(content_width);
                            ui.add_space(4.0);
                            if testing || saving || parent_locked {
                                ui.disable();
                            }

                            match state.tab {
                                RemotePcTab::General => {
                                    kit::strip_card(ui, palette, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new("Auto-detect from ~/.ssh/config")
                                                    .size(11.0)
                                                    .color(palette.text_primary),
                                            );
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    if kit::compact_button(
                                                        ui,
                                                        RichText::new("Scan Hosts").size(11.0),
                                                        palette,
                                                    )
                                                    .clicked()
                                                    {
                                                        let imported =
                                                            crate::remote::import_from_ssh_config();
                                                        if let Some(first) = imported.first() {
                                                            state.name = first.name.clone();
                                                            state.host = first.host.clone();
                                                            state.port_str = first.port.to_string();
                                                            state.user = first.user.clone();
                                                            state.key_path = first.key_path.clone();
                                                            state.test_result = Some(Ok(format!(
                                                                "Detected '{}' ({} hosts in ~/.ssh/config)",
                                                                first.name,
                                                                imported.len()
                                                            )));
                                                        } else {
                                                            state.test_result = Some(Err(
                                                                "No hosts found in ~/.ssh/config"
                                                                    .to_string(),
                                                            ));
                                                        }
                                                    }
                                                },
                                            );
                                        });
                                    });

                                    ui.add_space(12.0);
                                    kit::card(
                                        ui,
                                        palette,
                                        crate::lucide::SERVER,
                                        "Host details",
                                        |ui| {
                                            kit::field_label(ui, "Display Name", true, palette);
                                            kit::text_field(
                                                ui,
                                                &mut state.name,
                                                "e.g. Dev Cloud Server, Staging VPS",
                                                false,
                                                palette,
                                            );
                                            ui.add_space(12.0);
                                            kit::two_fields(
                                                ui,
                                                |ui| {
                                                    kit::field_label(
                                                        ui,
                                                        "Host / IP Address",
                                                        true,
                                                        palette,
                                                    );
                                                    kit::text_field(
                                                        ui,
                                                        &mut state.host,
                                                        "192.168.1.100 or vps.example.com",
                                                        false,
                                                        palette,
                                                    )
                                                },
                                                |ui| {
                                                    kit::field_label(ui, "Port", false, palette);
                                                    kit::text_field(
                                                        ui,
                                                        &mut state.port_str,
                                                        "22",
                                                        false,
                                                        palette,
                                                    )
                                                },
                                            );
                                            ui.add_space(12.0);
                                            // Non-obvious: this optional label was 11.5
                                            // before the restyle, unlike the 12px field labels.
                                            ui.label(
                                                RichText::new("Default Remote Directory (optional)")
                                                    .size(11.5)
                                                    .color(palette.text_secondary),
                                            );
                                            kit::text_field(
                                                ui,
                                                &mut state.remote_cwd,
                                                "/var/www or /home/ubuntu/app",
                                                false,
                                                palette,
                                            );
                                        },
                                    );
                                }
                                RemotePcTab::Ssh => {
                                    kit::card(
                                        ui,
                                        palette,
                                        crate::lucide::PLUG,
                                        "Connection",
                                        |ui| {
                                            kit::two_fields(
                                                ui,
                                                |ui| {
                                                    kit::field_label(
                                                        ui,
                                                        "SSH Port",
                                                        true,
                                                        palette,
                                                    );
                                                    kit::text_field(
                                                        ui,
                                                        &mut state.port_str,
                                                        "22",
                                                        false,
                                                        palette,
                                                    )
                                                },
                                                |ui| {
                                                    kit::field_label(
                                                        ui,
                                                        "SSH Username",
                                                        true,
                                                        palette,
                                                    );
                                                    kit::text_field(
                                                        ui,
                                                        &mut state.user,
                                                        "ubuntu",
                                                        false,
                                                        palette,
                                                    )
                                                },
                                            );
                                        },
                                    );

                                    ui.add_space(12.0);
                                    kit::card(
                                        ui,
                                        palette,
                                        crate::lucide::LOCK,
                                        "Authentication",
                                        |ui| {
                                            kit::field_label(
                                                ui,
                                                "SSH Private Key Path (optional if using agent/default)",
                                                false,
                                                palette,
                                            );
                                            ui.horizontal(|ui| {
                                                let browse_width = 108.0;
                                                let input_width =
                                                    (ui.available_width() - browse_width - 8.0)
                                                        .max(80.0);
                                                ui.allocate_ui_with_layout(
                                                    egui::vec2(input_width, 0.0),
                                                    egui::Layout::top_down(egui::Align::Min),
                                                    |ui| {
                                                        ui.set_width(input_width);
                                                        kit::text_field(
                                                            ui,
                                                            &mut state.key_path,
                                                            "e.g. ~/.ssh/id_ed25519 or /home/user/.ssh/id_rsa",
                                                            false,
                                                            palette,
                                                        );
                                                    },
                                                );
                                                ui.add_space(8.0);
                                                if kit::secondary_button(
                                                    ui,
                                                    RichText::new(format!(
                                                        "{} Browse...",
                                                        crate::lucide::FOLDER
                                                    ))
                                                    .size(11.0),
                                                    palette,
                                                )
                                                .clicked()
                                                {
                                                    if let Some(path) =
                                                        rfd::FileDialog::new().pick_file()
                                                    {
                                                        state.key_path =
                                                            path.to_string_lossy().to_string();
                                                    }
                                                }
                                            });

                                            ui.add_space(12.0);
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    RichText::new(
                                                        "SSH Password (optional if using key/agent)",
                                                    )
                                                    .size(12.0)
                                                    .strong()
                                                    .color(palette.text_secondary),
                                                );
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(egui::Align::Center),
                                                    |ui| {
                                                        let toggle = if state.show_password {
                                                            format!(
                                                                "{} Hide",
                                                                crate::lucide::EYE_OFF
                                                            )
                                                        } else {
                                                            format!("{} Show", crate::lucide::EYE)
                                                        };
                                                        if kit::compact_button(
                                                            ui,
                                                            toggle,
                                                            palette,
                                                        )
                                                        .clicked()
                                                        {
                                                            state.show_password =
                                                                !state.show_password;
                                                        }
                                                    },
                                                );
                                            });
                                            kit::text_field(
                                                ui,
                                                &mut state.password,
                                                "Enter SSH password (for password-based authentication)",
                                                !state.show_password,
                                                palette,
                                            );

                                            ui.add_space(12.0);
                                            kit::two_fields(
                                                ui,
                                                |ui| {
                                                    kit::switch(
                                                        ui,
                                                        &mut state.use_agent,
                                                        "Use local SSH agent authentication",
                                                        None,
                                                        palette,
                                                    )
                                                },
                                                |ui| {
                                                    kit::switch(
                                                        ui,
                                                        &mut state.strict_host_key,
                                                        "Strict host key check",
                                                        None,
                                                        palette,
                                                    )
                                                },
                                            );
                                        },
                                    );

                                    ui.add_space(12.0);
                                    kit::card(
                                        ui,
                                        palette,
                                        crate::lucide::ZAP,
                                        "Test connection",
                                        |ui| {
                                            let test_enabled = !testing
                                                && !saving
                                                && !state.host.trim().is_empty();
                                            let ssh_status = if testing {
                                                kit::TestStatus::Checking
                                            } else {
                                                match state.test_result.clone() {
                                                    Some(Ok(message)) => {
                                                        kit::TestStatus::Success(message)
                                                    }
                                                    Some(Err(error)) => {
                                                        kit::TestStatus::Failure {
                                                        text: error.clone(),
                                                        tooltip: error,
                                                    }
                                                    }
                                                    None => kit::TestStatus::Untested,
                                                }
                                            };
                                            kit::test_status(
                                                ui,
                                                palette,
                                                RichText::new(format!(
                                                    "{} Test SSH Connection",
                                                    crate::lucide::ZAP
                                                ))
                                                .color(palette.accent)
                                                .into(),
                                                test_enabled,
                                                ssh_status,
                                                || {
                                                    let port = state
                                                        .port_str
                                                        .trim()
                                                        .parse::<u16>()
                                                        .unwrap_or(22);
                                                    let host_obj = crate::config::SshRemoteHost {
                                                        id: "test".to_string(),
                                                        name: state.name.clone(),
                                                        host: state.host.clone(),
                                                        port,
                                                        user: state.user.clone(),
                                                        key_path: state.key_path.clone(),
                                                        password: state.password.clone(),
                                                        credential_ref: None,
                                                        remote_cwd: state.remote_cwd.clone(),
                                                        use_agent: state.use_agent,
                                                        strict_host_key: state.strict_host_key,
                                                        rdp: state.rdp.clone(),
                                                        vnc: state.vnc.clone(),
                                                    };
                                                    let (sender, receiver) =
                                                        std::sync::mpsc::channel();
                                                    state.test_result = None;
                                                    state.pending_test = Some(receiver);
                                                    let ctx = ctx.clone();
                                                    std::thread::spawn(move || {
                                                        let _ = sender.send(
                                                            crate::remote::test_ssh_connection(
                                                                &host_obj,
                                                                timeout_seconds,
                                                            ),
                                                        );
                                                        ctx.request_repaint();
                                                    });
                                                },
                                            );
                                        },
                                    );
                                }
                                RemotePcTab::Rdp => {
                                    use crate::remote_desktop::credentials::DesktopProtocol;
                                    let protocol = DesktopProtocol::Rdp;
                                    let detection_host = state.remote_detection_host();
                                    let timeout = std::time::Duration::from_secs(u64::from(
                                        timeout_seconds.clamp(5, 120),
                                    ));
                                    let open_desktop = state.server_detection.show(
                                        ui,
                                        &detection_host,
                                        protocol,
                                        timeout,
                                        config_path,
                                        palette,
                                    );
                                    if let Some((port, loopback)) =
                                        state.server_detection.take_started_xrdp(&detection_host)
                                    {
                                        action = state.open_saved_desktop(protocol, Some((port, loopback)));
                                    } else if open_desktop {
                                        action = state.open_saved_desktop(protocol, None);
                                    }
                                    let mut notices = Vec::new();
                                    if let Some((port, verified_tunnel)) = state
                                        .server_detection
                                        .take_action_port_update(&detection_host, protocol)
                                    {
                                        let profile = state.rdp.get_or_insert_with(Default::default);
                                        if verified_tunnel {
                                            profile.tunnel_via_ssh = true;
                                        }
                                        profile.port = port;
                                        profile.port_auto = true;
                                        profile.port_manual = Some(false);
                                        notices.push(if verified_tunnel {
                                            format!("SSH tunnel enabled on verified RDP port {port}.")
                                        } else {
                                            format!("Port {port} applied from the post-action scan.")
                                        });
                                    }
                                    let configured_port =
                                        state.rdp.as_ref().map_or(3389, |profile| profile.port);
                                    if let Some(port) = state.server_detection.suggested_port(
                                        &detection_host,
                                        protocol,
                                        configured_port,
                                    ) {
                                        notices
                                            .push(format!("Detected RDP listener on port {port}."));
                                        let automatic = state.rdp.as_ref().is_none_or(|profile| {
                                            profile.port_manual != Some(true) && profile.gateway.trim().is_empty()
                                        });
                                        let use_response = !automatic && ui.button(format!("Use {port}")).clicked();
                                        if automatic || use_response {
                                            let profile =
                                                state.rdp.get_or_insert_with(Default::default);
                                            profile.port = port;
                                            profile.port_auto = true;
                                            profile.port_manual = Some(false);
                                            let updated_host = state.remote_detection_host();
                                            state.server_detection.retain_scan_after_port_edit(
                                                &detection_host, &updated_host, protocol,
                                            );
                                        }
                                    }

                                    kit::strip_card(ui, palette, |ui| {
                                        ui.horizontal(|ui| {
                                            state.server_detection.show_strip(
                                                ui,
                                                &detection_host,
                                                protocol,
                                                timeout,
                                                palette,
                                            );
                                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                ui.add_space(8.0);
                                                crate::remote_desktop::editor::rdp_enable_switch(ui, &mut state.rdp, desktop_defaults, palette);
                                            });
                                        });
                                        if detection_host.host.trim().is_empty()
                                            || detection_host.user.trim().is_empty()
                                        {
                                            kit::hint(ui, palette, "Enter the SSH host and username to scan.");
                                        }
                                        for notice in &notices { kit::status_line(ui, palette, notice); }
                                    });

                                    ui.add_space(12.0);
                                    kit::card(
                                        ui,
                                        palette,
                                        crate::lucide::SHIELD,
                                        "Connection & security",
                                        |ui| {
                                            crate::remote_desktop::editor::rdp_connection(
                                                ui,
                                                &mut state.rdp,
                                                desktop_defaults,
                                                palette,
                                            );
                                        },
                                    );

                                    ui.add_space(12.0);
                                    kit::card(
                                        ui,
                                        palette,
                                        crate::lucide::LOCK,
                                        "Credentials",
                                        |ui| {
                                            crate::remote_desktop::editor::rdp_credentials(
                                                ui,
                                                &mut state.rdp,
                                                &mut state.rdp_password,
                                                palette,
                                            );
                                            ui.add_space(12.0);
                                            let request = if state
                                                .rdp
                                                .as_ref()
                                                .is_some_and(|profile| profile.enabled)
                                            {
                                                let (port, security, tunnel_via_ssh, gateway) = {
                                                    let profile = state.rdp.as_ref().unwrap();
                                                    (
                                                        profile.port,
                                                        profile.security,
                                                        profile.tunnel_via_ssh,
                                                        (!profile.gateway.trim().is_empty())
                                                            .then(|| profile.gateway.clone()),
                                                    )
                                                };
                                                if state.host.trim().is_empty() || port == 0 {
                                                    None
                                                } else {
                                                    let mut ssh_host = state.remote_detection_host();
                                                    ssh_host.password.clear();
                                                    Some(crate::remote_desktop::probe::ProbeRequest {
                                                        host: state
                                                            .host
                                                            .trim()
                                                            .trim_matches(['[', ']'])
                                                            .into(),
                                                        port,
                                                        protocol,
                                                        rdp_security: security,
                                                        ssh_host: Some(ssh_host),
                                                        tunnel_via_ssh,
                                                        gateway,
                                                        config_path: Some(config_path.to_owned()),
                                                    })
                                                }
                                            } else {
                                                None
                                            };
                                            state.rdp_probe.show(
                                                ui,
                                                request,
                                                "Enter the host and port first.",
                                                timeout,
                                                palette,
                                            );
                                        },
                                    );

                                    ui.add_space(12.0);
                                    kit::card(
                                        ui,
                                        palette,
                                        crate::lucide::MONITOR,
                                        "Display & performance",
                                        |ui| {
                                            crate::remote_desktop::editor::rdp_display(
                                                ui,
                                                &mut state.rdp,
                                                desktop_defaults,
                                                palette,
                                            );
                                        },
                                    );

                                    ui.add_space(12.0);
                                    kit::card(
                                        ui,
                                        palette,
                                        crate::lucide::KEYBOARD,
                                        "Input & sharing",
                                        |ui| {
                                            crate::remote_desktop::editor::rdp_input(
                                                ui,
                                                &mut state.rdp,
                                                palette,
                                            );
                                        },
                                    );

                                    ui.add_space(12.0);
                                    kit::card(
                                        ui,
                                        palette,
                                        crate::lucide::FOLDER,
                                        "Devices & session",
                                        |ui| {
                                            crate::remote_desktop::editor::rdp_devices(
                                                ui,
                                                &mut state.rdp,
                                                palette,
                                            );
                                        },
                                    );
                                }
                                RemotePcTab::Vnc => {
                                    use crate::remote_desktop::credentials::DesktopProtocol;
                                    let protocol = DesktopProtocol::Vnc;
                                    let detection_host = state.remote_detection_host();
                                    let timeout = std::time::Duration::from_secs(u64::from(
                                        timeout_seconds.clamp(5, 120),
                                    ));
                                    let open_desktop = state.server_detection.show(
                                        ui,
                                        &detection_host,
                                        protocol,
                                        timeout,
                                        config_path,
                                        palette,
                                    );
                                    if open_desktop {
                                        action = state.open_saved_desktop(protocol, None);
                                    }
                                    let mut notices = Vec::new();
                                    if let Some((port, verified_tunnel)) = state
                                        .server_detection
                                        .take_action_port_update(&detection_host, protocol)
                                    {
                                        state.vnc_port_text = port.to_string();
                                        let profile =
                                            state.vnc.get_or_insert_with(Default::default);
                                        if verified_tunnel {
                                            profile.tunnel_via_ssh = true;
                                        }
                                        profile.port = port;
                                        profile.port_auto = true;
                                        profile.port_manual = Some(false);
                                        notices.push(if verified_tunnel {
                                            format!("SSH tunnel enabled on verified VNC port {port}.")
                                        } else {
                                            format!("Port {port} applied from the post-action scan.")
                                        });
                                    }
                                    let configured_port =
                                        state.vnc.as_ref().map_or(DEFAULT_VNC_PORT, |profile| profile.port);
                                    let displays =
                                        state.server_detection.vnc_displays(&detection_host);
                                    if displays.len() > 1 {
                                        notices.push("Detected displays:".to_owned());
                                        for display in &displays {
                                            let label = format!(
                                                "{} → {}{}",
                                                display.display,
                                                display.port,
                                                display.user.as_deref().map_or(
                                                    String::new(),
                                                    |user| format!(" · {user}")
                                                )
                                            );
                                            let display_response = ui.selectable_label(
                                                configured_port == display.port,
                                                label,
                                            );
                                            kit::focus_ring(
                                                ui,
                                                palette,
                                                &display_response,
                                                display_response.rect,
                                                10.0,
                                            );
                                            if display_response.clicked() {
                                                state.vnc_port_text = display.port.to_string();
                                                let profile =
                                                    state.vnc.get_or_insert_with(Default::default);
                                                profile.port = display.port;
                                                profile.port_auto = true;
                                                profile.port_manual = Some(false);
                                            }
                                        }
                                    } else if let Some(port) = state.server_detection.suggested_port(
                                        &detection_host,
                                        protocol,
                                        configured_port,
                                    ) {
                                        notices
                                            .push(format!("Detected VNC listener on port {port}."));
                                        let automatic = state.vnc.as_ref().is_none_or(|profile| {
                                            profile.port_manual != Some(true)
                                        });
                                        let use_response = !automatic && ui.button(format!("Use {port}")).clicked();
                                        if automatic || use_response {
                                            state.vnc_port_text = port.to_string();
                                            let profile =
                                                state.vnc.get_or_insert_with(Default::default);
                                            profile.port = port;
                                            profile.port_auto = true;
                                            profile.port_manual = Some(false);
                                            let updated_host = state.remote_detection_host();
                                            state.server_detection.retain_scan_after_port_edit(
                                                &detection_host, &updated_host, protocol,
                                            );
                                        }
                                    }

                                    kit::strip_card(ui, palette, |ui| {
                                        ui.horizontal(|ui| {
                                            state.server_detection.show_strip(ui, &detection_host, protocol, timeout, palette);
                                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                ui.add_space(8.0);
                                                crate::remote_desktop::editor::vnc_enable_switch(ui, &mut state.vnc, &state.host, desktop_defaults, palette);
                                            });
                                        });
                                        if detection_host.host.trim().is_empty()
                                            || detection_host.user.trim().is_empty()
                                        {
                                            kit::hint(ui, palette, "Enter the SSH host and username to scan.");
                                        }
                                        for notice in &notices { kit::status_line(ui, palette, notice); }
                                    });

                                    ui.add_space(12.0);
                                    kit::card(
                                        ui,
                                        palette,
                                        crate::lucide::PLUG,
                                        "Connection",
                                        |ui| {
                                            crate::remote_desktop::editor::vnc_connection(
                                                ui,
                                                &mut state.vnc,
                                                &mut state.vnc_port_text,
                                                &state.host,
                                                desktop_defaults,
                                                palette,
                                            );
                                        },
                                    );

                                    ui.add_space(12.0);
                                    kit::card(
                                        ui,
                                        palette,
                                        crate::lucide::LOCK,
                                        "Credentials",
                                        |ui| {
                                            crate::remote_desktop::editor::vnc_credentials(
                                                ui,
                                                &mut state.vnc,
                                                &mut state.vnc_password,
                                                palette,
                                            );
                                            ui.add_space(12.0);
                                            let tunnel_via_ssh = if let Some(profile) = state
                                                .vnc
                                                .as_ref()
                                                .filter(|profile| profile.enabled)
                                            {
                                                Some(profile.tunnel_via_ssh)
                                            } else {
                                                None
                                            };
                                            let request = tunnel_via_ssh.and_then(|tunnel_via_ssh| {
                                                crate::remote_desktop::editor::vnc_port(
                                                    &state.vnc_port_text,
                                                    &state.host,
                                                )
                                                .filter(|_| !state.host.trim().is_empty())
                                                .map(|port| {
                                                    let mut ssh_host =
                                                        state.remote_detection_host();
                                                    ssh_host.password.clear();
                                                    crate::remote_desktop::probe::ProbeRequest {
                                                        host: state
                                                            .host
                                                            .trim()
                                                            .trim_matches(['[', ']'])
                                                            .into(),
                                                        port,
                                                        protocol,
                                                        rdp_security: Default::default(),
                                                        ssh_host: Some(ssh_host),
                                                        tunnel_via_ssh,
                                                        gateway: None,
                                                        config_path: Some(config_path.to_owned()),
                                                    }
                                                })
                                            });
                                            state.vnc_probe.show(
                                                ui,
                                                request,
                                                "Enter the host and a valid port or display first.",
                                                timeout,
                                                palette,
                                            );
                                        },
                                    );

                                    ui.add_space(12.0);
                                    kit::card(
                                        ui,
                                        palette,
                                        crate::lucide::ACTIVITY,
                                        "Display & clipboard",
                                        |ui| {
                                            crate::remote_desktop::editor::vnc_display(
                                                ui,
                                                &mut state.vnc,
                                                desktop_defaults,
                                                palette,
                                            );
                                        },
                                    );

                                    ui.add_space(12.0);
                                    kit::card(
                                        ui,
                                        palette,
                                        crate::lucide::SPARKLES,
                                        "Behavior",
                                        |ui| {
                                            crate::remote_desktop::editor::vnc_behavior(
                                                ui,
                                                &mut state.vnc,
                                                palette,
                                            );
                                        },
                                    );

                                    ui.add_space(12.0);
                                    kit::collapsible_card(
                                        ui,
                                        palette,
                                        crate::lucide::SLIDERS,
                                        "Advanced",
                                        &mut state.vnc_advanced_open,
                                        |ui| {
                                            crate::remote_desktop::editor::vnc_advanced(
                                                ui,
                                                &mut state.vnc,
                                                palette,
                                            );
                                        },
                                    );

                                    ui.add_space(12.0);
                                    kit::collapsible_card(
                                        ui,
                                        palette,
                                        crate::lucide::INFO,
                                        "Notes",
                                        &mut state.vnc_notes_open,
                                        |ui| {
                                            crate::remote_desktop::editor::vnc_notes(
                                                ui,
                                                palette,
                                            );
                                        },
                                    );
                                }
                            }

                            validation_error = if state.name.trim().is_empty()
                                || state.host.trim().is_empty()
                            {
                                Some("General: enter a display name and host address.")
                            } else if state
                                .port_str
                                .trim()
                                .parse::<u16>()
                                .ok()
                                .filter(|port| *port > 0)
                                .is_none()
                            {
                                Some("SSH: enter a port from 1 to 65535.")
                            } else if state.user.trim().is_empty() {
                                Some("SSH: enter a username.")
                            } else if state.rdp.as_ref().is_some_and(|profile| {
                                profile.enabled
                                    && (profile.port == 0
                                        || (!profile.same_username_as_ssh
                                            && profile.username.trim().is_empty())
                                        || (profile.resolution
                                            == crate::remote_desktop::profile::Resolution::Fixed
                                            && (!(1..=8192).contains(&profile.width)
                                                || !(1..=8192).contains(&profile.height))))
                            }) {
                                Some("RDP: check the port, username, and fixed resolution.")
                            } else if state.vnc.as_ref().is_some_and(|profile| {
                                profile.enabled
                                    && crate::remote_desktop::editor::vnc_port(
                                        &state.vnc_port_text,
                                        &state.host,
                                    )
                                    .is_none()
                            }) {
                                Some("VNC: enter a valid port or display for this host.")
                            } else {
                                None
                            };

                            if saving {
                                ui.add_space(10.0);
                                ui.label(
                                    RichText::new("Saving credentials…")
                                        .size(12.0)
                                        .color(palette.text_muted),
                                );
                            }
                        ui.add_space(20.0);
                                    },
                                );
                            });
                        });
                ui.allocate_space(egui::vec2(column_width, content_height));
                kit::paint_overlay_scrollbar(ui, palette, &output);
                ui.set_clip_rect(content_clip);

                ui.add_space(2.0);

                // Pinned footer: unchanged button styles, minus the SSH test controls.
                ui.vertical(|ui| {
                    if let Some(error) = validation_error {
                        ui.label(RichText::new(error).size(12.0).color(palette.danger));
                    } else if let Some(error) = state.server_detection.desktop_sign_in_error() {
                        ui.label(RichText::new(error).small().color(palette.warning));
                    } else {
                        ui.allocate_space(egui::vec2(ui.available_width(), 14.0));
                    }
                    ui.horizontal(|ui| {
                    if state.is_edit {
                        if let Some(id_to_del) = state.editing_id.clone() {
                            let del_btn = egui::Button::new(
                                RichText::new("Delete Host").size(11.5).color(palette.danger),
                            )
                            .fill(palette.danger_subtle);
                            let delete_response =
                                ui.add_enabled(!saving && !parent_locked, del_btn);
                            kit::focus_ring(ui, palette, &delete_response, delete_response.rect, 10.0);
                            if delete_response.clicked() {
                                action = ModalAction::DeleteSshHost(id_to_del);
                                state.open = false;
                            }
                            let desktop = match state.tab {
                                RemotePcTab::Rdp => Some((crate::remote_desktop::credentials::DesktopProtocol::Rdp, "Open RDP")),
                                RemotePcTab::Vnc => Some((crate::remote_desktop::credentials::DesktopProtocol::Vnc, "Open VNC")),
                                _ => None,
                            };
                            if let Some((protocol, label)) = desktop {
                                ui.add_enabled_ui(!saving && !parent_locked, |ui| {
                                    if kit::secondary_button(ui, label, palette)
                                        .on_hover_text("Open the saved connection profile")
                                        .clicked()
                                    {
                                        action = state.open_saved_desktop(protocol, None);
                                    }
                                });
                            }
                        }
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let save_btn = egui::Button::new(
                            RichText::new("Save Host")
                                .size(12.0)
                                .strong()
                                .color(palette.accent_text),
                        )
                        .fill(palette.accent)
                        .rounding(Rounding::same(8.0))
                        .min_size(egui::vec2(95.0, 28.0));

                        let mut host_obj = state.host_for_save();
                        let save_response = ui.add_enabled(
                            !testing && !saving && !parent_locked && validation_error.is_none()
                                && state.has_changes(&host_obj),
                            save_btn,
                        );
                        kit::focus_ring(ui, palette, &save_response, save_response.rect, 8.0);
                        if save_response.clicked() {
                            if state.editing_id.is_none() {
                                host_obj.id = format!("ssh_{}", uuid_short());
                            }
                            host_obj.credential_ref = None;

                            if state.rdp_password.value.is_empty()
                                && state.vnc_password.value.is_empty()
                            {
                                action = ModalAction::SaveSshHost(
                                    host_obj,
                                    state.editing_id.clone(),
                                    Default::default(),
                                );
                                state.open = state.is_edit;
                                is_open = state.is_edit;
                            } else {
                                state.save_desktop_passwords(host_obj, ctx);
                            }
                        }

                        let cancel_btn = egui::Button::new(
                            RichText::new("Cancel")
                                .size(12.0)
                                .color(palette.text_secondary),
                        )
                        .fill(palette.bg_button)
                        .stroke(Stroke::NONE)
                        .rounding(Rounding::same(8.0))
                        .min_size(egui::vec2(75.0, 28.0));
                        let cancel_response = ui.add_enabled(!parent_locked, cancel_btn);
                        kit::focus_ring(ui, palette, &cancel_response, cancel_response.rect, 8.0);
                        if cancel_response.clicked() {
                            state.open = false;
                            is_open = false;
                        }
                    });
                    });
                });

                ui.add_space(4.0);
            });
        });

    if parent_locked {
        is_open = true;
        window_open = true;
    }
    if !is_open || !window_open {
        state.open = false;
    }
    if !state.open {
        state.pending_test = None;
        state.clear_desktop_passwords();
    }
    action
}

fn uuid_short() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let d = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    format!("{:x}", d.as_millis() % 0xffffff)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseConfirmChoice {
    None,
    Cancel,
    StopAndExit,
    KeepRunningAndExit,
}

pub fn render_close_confirmation_modal(
    ctx: &Context,
    open: &mut bool,
    running_servers: &[(String, Option<u16>, Option<u32>)],
    palette: &ThemePalette,
) -> CloseConfirmChoice {
    if !*open {
        return CloseConfirmChoice::None;
    }

    if ctx.input(|i| i.key_pressed(Key::Escape)) {
        *open = false;
        return CloseConfirmChoice::Cancel;
    }

    let mut choice = CloseConfirmChoice::None;
    let mut is_open = *open;

    let screen = ctx.screen_rect();
    let modal_w = 460.0_f32.min(screen.width() - 40.0).max(320.0);

    Window::new(RichText::new("Exit Server Launcher").size(17.0).strong())
        .id(egui::Id::new("exit_confirmation_modal_dialog"))
        .open(&mut is_open)
        .collapsible(false).resizable(false)
        .default_pos(screen.center()).pivot(egui::Align2::CENTER_CENTER)
        .min_width(modal_w).max_width(modal_w)
        .frame(egui::Frame::none().fill(palette.bg_card)
            .stroke(Stroke::NONE).rounding(Rounding::same(14.0))
            .shadow(egui::epaint::Shadow { offset: egui::vec2(0.0, 4.0), blur: 16.0, spread: 0.0, color: Color32::from_black_alpha(120) })
            .inner_margin(egui::Margin::same(18.0)))
        .show(ctx, |ui| {
            *ui.visuals_mut() = palette.egui_visuals();
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
            ui.spacing_mut().button_padding = egui::vec2(10.0, 4.0);
            ui.vertical(|ui| {
                // Header with warning icon
                ui.horizontal(|ui| {
                    ui.label(RichText::new(crate::lucide::ALERT_TRIANGLE).size(16.0).color(palette.warning));
                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new("Active Servers Still Running")
                                .size(13.0)
                                .strong()
                                .color(palette.text_primary),
                        );
                        ui.label(
                            RichText::new(format!(
                                "You have {} active server{} running.",
                                running_servers.len(),
                                if running_servers.len() == 1 { "" } else { "s" }
                            ))
                            .size(12.0)
                            .color(palette.text_muted),
                        );
                    });
                });

                ui.add_space(4.0);

                ui.label(
                    RichText::new("You can stop these servers or leave them running in the background.")
                        .size(12.5)
                        .color(palette.text_secondary),
                );

                ui.add_space(8.0);

                // Running servers list
                egui::Frame::none()
                    .fill(palette.bg_subtle)
                    .stroke(Stroke::NONE)
                    .rounding(Rounding::same(12.0))
                    .inner_margin(egui::Margin::symmetric(10.0, 8.0))
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, true])
                            .max_height(120.0)
                            .show(ui, |ui| {
                                for (name, port, pid) in running_servers {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(RichText::new("●").size(10.0).color(palette.success));
                                        ui.label(RichText::new(name).size(12.0).strong().color(palette.text_primary));
                                        if let Some(p) = port {
                                            if *p > 0 {
                                                ui.label(RichText::new(format!(":{}", p)).size(11.0).color(palette.accent));
                                            }
                                        }
                                        if let Some(id) = pid {
                                            ui.label(RichText::new(format!("(PID {})", id)).size(10.5).color(palette.text_muted));
                                        }
                                    });
                                }
                            });
                    });

                ui.add_space(6.0);

                // Action buttons: Cancel, Keep Running & Exit, Stop & Exit
                ui.horizontal(|ui| {
                    if ui.add(
                        egui::Button::new(RichText::new("Cancel").size(11.5).color(palette.text_secondary))
                            .min_size(egui::vec2(0.0, 28.0))
                            .fill(palette.bg_button)
                            .stroke(Stroke::NONE)
                            .rounding(Rounding::same(8.0))
                    ).clicked() {
                        choice = CloseConfirmChoice::Cancel;
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let btn_stop = egui::Button::new(
                            RichText::new(format!("{} Stop & Exit", crate::lucide::STOP)).size(12.0).strong().color(Color32::WHITE),
                        )
                        .fill(palette.danger)
                        .stroke(Stroke::NONE)
                        .rounding(Rounding::same(8.0))
                        .min_size(egui::vec2(0.0, 28.0));

                        if ui.add(btn_stop).clicked() {
                            choice = CloseConfirmChoice::StopAndExit;
                        }

                        let btn_keep = egui::Button::new(
                            RichText::new("Keep Running & Exit").size(12.0).color(palette.text_primary),
                        )
                        .fill(palette.bg_button)
                        .stroke(Stroke::NONE)
                        .rounding(Rounding::same(8.0))
                        .min_size(egui::vec2(0.0, 28.0));

                        if ui.add(btn_keep).hover_tip("Leave processes active in the background. Server Launcher will reconnect to them when reopened.").clicked() {
                            choice = CloseConfirmChoice::KeepRunningAndExit;
                        }
                    });
                });
            });
        });

    if !is_open && choice == CloseConfirmChoice::None {
        choice = CloseConfirmChoice::Cancel;
    }

    if choice != CloseConfirmChoice::None {
        *open = false;
    }

    choice
}

// ═════════════════════════════════════════════════════════════════════════════
// SCRIPT MODAL (Create / Edit Custom Script)
// ═════════════════════════════════════════════════════════════════════════════
pub fn render_script_modal(
    ctx: &Context,
    state: &mut ScriptModalState,
    palette: &ThemePalette,
) -> Option<CustomScript> {
    if !state.open {
        return None;
    }
    if ctx.input(|input| input.key_pressed(Key::Escape)) {
        state.open = false;
        return None;
    }
    let mut result = None;
    let title = if state.is_edit {
        "Edit script"
    } else {
        "New script"
    };
    let screen = ctx.screen_rect();
    let modal_w = 560.0_f32.min((screen.width() - 64.0).max(200.0));
    let max_h = 560.0_f32.min((screen.height() - 96.0).max(200.0));
    let mut window_open = state.open;
    let mut is_open = state.open;
    let dialog_id = egui::Id::new("script_modal_dialog");
    modal_backdrop(ctx, dialog_id);
    Window::new(RichText::new(title).size(17.0).strong())
        .id(dialog_id)
        .order(egui::Order::Foreground)
        .open(&mut window_open)
        .collapsible(false)
        .resizable(false)
        .movable(true)
        .default_pos(screen.center())
        .pivot(egui::Align2::CENTER_CENTER)
        .min_width(modal_w)
        .max_width(modal_w)
        .fixed_size(egui::vec2(modal_w, max_h))
        .frame(
            egui::Frame::none()
                .fill(palette.bg_card)
                .stroke(Stroke::NONE)
                .rounding(Rounding::same(14.0))
                .shadow(egui::epaint::Shadow {
                    offset: egui::vec2(0.0, 4.0),
                    blur: 16.0,
                    spread: 0.0,
                    color: Color32::from_black_alpha(120),
                })
                .inner_margin(egui::Margin::same(18.0)),
        )
        .show(ctx, |ui| {
            *ui.visuals_mut() = palette.egui_visuals();
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
            ui.spacing_mut().interact_size.y = 26.0;
            ui.spacing_mut().button_padding = egui::vec2(10.0, 4.0);
            ui.style_mut()
                .text_styles
                .insert(egui::TextStyle::Body, egui::FontId::proportional(12.0));
            ui.style_mut()
                .text_styles
                .insert(egui::TextStyle::Button, egui::FontId::proportional(11.5));
            ui.style_mut()
                .text_styles
                .insert(egui::TextStyle::Monospace, egui::FontId::monospace(11.5));
            ui.visuals_mut().widgets.inactive.weak_bg_fill = palette.bg_button;
            ui.label(
                RichText::new("Save a reusable script for this host.")
                    .size(11.5)
                    .color(palette.text_muted),
            );
            ui.add_space(8.0);
            let body_height =
                (ui.available_height() - 40.0 - 2.0 * ui.spacing().item_spacing.y).max(0.0);
            egui::ScrollArea::vertical()
                .id_salt(("script_modal_body", &state.id))
                .max_height(body_height)
                .auto_shrink([false, false])
                .drag_to_scroll(false)
                .show(ui, |ui| {
                    if let Some(error) = &state.error {
                        ui.label(RichText::new(error).size(11.5).color(palette.danger));
                    }
                    // Script name and interpreter use the same field sizing as the server form.
                    ui.label(RichText::new("Script name *").size(12.0).strong());
                    ui.add(
                        egui::TextEdit::singleline(&mut state.name)
                            .text_color(palette.text_secondary)
                            .margin(egui::vec2(8.0, 6.0))
                            .min_size(egui::vec2(0.0, 30.0))
                            .clip_text(true)
                            .desired_width(ui.available_width())
                            .hint_text(
                                RichText::new("e.g. Health check or database backup")
                                    .color(palette.text_muted),
                            ),
                    );
                    ui.add_space(8.0);
                    // Shell / interpreter selection preserves the saved interpreter when editing.
                    ui.horizontal(|ui| {
                        ui.set_min_height(30.0);
                        ui.label(RichText::new("Interpreter").size(12.0).strong());
                        egui::ComboBox::from_id_salt("script_shell_combo")
                            .selected_text(
                                RichText::new(&state.shell).color(palette.text_secondary),
                            )
                            .width(160.0_f32.min(ui.available_width().max(0.0)))
                            .show_ui(ui, |ui| {
                                if cfg!(windows) && state.host_id.is_none() {
                                    for shell in ["powershell.exe", "pwsh", "cmd.exe", "python"] {
                                        ui.selectable_value(
                                            &mut state.shell,
                                            shell.to_string(),
                                            shell,
                                        );
                                    }
                                }
                                for shell in ["bash", "sh", "python3", "zsh"] {
                                    ui.selectable_value(&mut state.shell, shell.to_string(), shell);
                                }
                            });
                    });
                    ui.add_space(8.0);
                    // The directory gets a full row so long paths cannot displace Browse.
                    ui.label(RichText::new("Working directory").size(12.0).strong());
                    ui.horizontal(|ui| {
                        let width =
                            (ui.available_width() - 76.0 - ui.spacing().item_spacing.x).max(0.0);
                        ui.add_sized(
                            [width, 30.0],
                            egui::TextEdit::singleline(&mut state.cwd)
                                .text_color(palette.text_secondary)
                                .font(egui::TextStyle::Monospace)
                                .margin(egui::vec2(8.0, 6.0))
                                .min_size(egui::vec2(0.0, 30.0))
                                .clip_text(true)
                                .hint_text(
                                    RichText::new("Optional · current directory")
                                        .color(palette.text_muted),
                                ),
                        );
                        let browse = egui::Button::new(
                            RichText::new("Browse…")
                                .size(11.5)
                                .color(palette.text_secondary),
                        )
                        .fill(palette.bg_button)
                        .stroke(Stroke::NONE)
                        .rounding(Rounding::same(8.0));
                        if ui.add_sized([76.0, 30.0], browse).clicked() {
                            if let Some(path) = rfd::FileDialog::new().pick_folder() {
                                state.cwd = path.to_string_lossy().into_owned();
                            }
                        }
                    });
                    ui.add_space(8.0);
                    // Startup behaviour stays explicit and separate from the code editor.
                    egui::Frame::none()
                        .fill(palette.bg_subtle)
                        .rounding(Rounding::same(10.0))
                        .inner_margin(egui::Margin::same(8.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.checkbox(
                                &mut state.autostart,
                                RichText::new("Run automatically")
                                    .size(11.5)
                                    .color(palette.text_primary),
                            );
                            ui.label(
                                RichText::new(
                                    "Run when the launcher opens or connects to this host.",
                                )
                                .size(10.5)
                                .color(palette.text_muted),
                            );
                        });
                    ui.add_space(8.0);
                    ui.label(RichText::new("Script content *").size(12.0).strong());
                    let editor_height = (body_height - 300.0).clamp(120.0, 280.0);
                    egui::Frame::none()
                        .fill(palette.terminal_bg)
                        .rounding(Rounding::same(8.0))
                        .inner_margin(egui::Margin::same(8.0))
                        .show(ui, |ui| {
                            egui::ScrollArea::vertical()
                                .id_salt(("script_modal_editor", &state.id))
                                .min_scrolled_height(editor_height)
                                .max_height(editor_height)
                                .auto_shrink([false, false])
                                .drag_to_scroll(false)
                                .show(ui, |ui| {
                                    ui.add(
                                        egui::TextEdit::multiline(&mut state.script_body)
                                            .code_editor()
                                            .text_color(palette.text_secondary)
                                            .frame(false)
                                            .hint_text(
                                                RichText::new("Enter your script…")
                                                    .color(palette.text_muted),
                                            )
                                            .desired_rows(1)
                                            .desired_width(ui.available_width())
                                            .min_size(egui::vec2(0.0, editor_height)),
                                    );
                                });
                        });
                });
            ui.add_space(10.0);
            // Save and Cancel stay outside the scrolling form.
            ui.horizontal(|ui| {
                ui.set_min_height(30.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let save = egui::Button::new(
                        RichText::new(format!("{} Save script", crate::lucide::SAVE))
                            .size(11.5)
                            .color(palette.accent_text),
                    )
                    .fill(palette.accent)
                    .stroke(Stroke::NONE)
                    .rounding(Rounding::same(8.0))
                    .min_size(egui::vec2(104.0, 30.0));
                    if ui.add(save).clicked() {
                        if state.name.trim().is_empty() {
                            state.error = Some("Script name cannot be empty".to_string());
                        } else if state.script_body.trim().is_empty() {
                            state.error = Some("Script body cannot be empty".to_string());
                        } else {
                            result = Some(CustomScript {
                                id: state.id.clone(),
                                name: state.name.trim().to_string(),
                                script: state.script_body.clone(),
                                shell: state.shell.trim().to_string(),
                                cwd: state.cwd.trim().to_string(),
                                autostart: state.autostart,
                                host_id: state.host_id.clone(),
                            });
                            state.open = false;
                            is_open = false;
                        }
                    }
                    let cancel = egui::Button::new(
                        RichText::new("Cancel")
                            .size(11.5)
                            .color(palette.text_secondary),
                    )
                    .fill(palette.bg_button)
                    .stroke(Stroke::NONE)
                    .rounding(Rounding::same(8.0))
                    .min_size(egui::vec2(76.0, 30.0));
                    if ui.add(cancel).clicked() {
                        is_open = false;
                    }
                });
            });
        });
    if !window_open || !is_open {
        state.open = false;
    }
    result
}

// ═════════════════════════════════════════════════════════════════════════════
// SAVED COMMAND MODAL (Create / Edit Custom Command)
// ═════════════════════════════════════════════════════════════════════════════
pub fn render_command_modal(
    ctx: &Context,
    state: &mut CommandModalState,
    palette: &ThemePalette,
) -> Option<SavedCommand> {
    if !state.open {
        return None;
    }
    if ctx.input(|input| input.key_pressed(Key::Escape)) {
        state.open = false;
        return None;
    }
    let mut result = None;
    let title = if state.is_edit {
        "Edit command"
    } else {
        "Save command"
    };
    let screen = ctx.screen_rect();
    let modal_w = 520.0_f32.min((screen.width() - 64.0).max(200.0));
    let max_h = 480.0_f32.min((screen.height() - 96.0).max(200.0));
    let mut window_open = state.open;
    let mut is_open = state.open;
    let dialog_id = egui::Id::new("command_modal_dialog");
    modal_backdrop(ctx, dialog_id);
    Window::new(RichText::new(title).size(17.0).strong())
        .id(dialog_id)
        .order(egui::Order::Foreground)
        .open(&mut window_open)
        .collapsible(false).resizable(false).movable(true)
        .default_pos(screen.center()).pivot(egui::Align2::CENTER_CENTER)
        .min_width(modal_w).max_width(modal_w)
        .fixed_size(egui::vec2(modal_w, max_h))
        .frame(egui::Frame::none().fill(palette.bg_card).stroke(Stroke::NONE)
            .rounding(Rounding::same(14.0))
            .shadow(egui::epaint::Shadow { offset: egui::vec2(0.0, 4.0), blur: 16.0, spread: 0.0, color: Color32::from_black_alpha(120) })
            .inner_margin(egui::Margin::same(18.0)))
        .show(ctx, |ui| {
            *ui.visuals_mut() = palette.egui_visuals();
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
            ui.spacing_mut().interact_size.y = 26.0;
            ui.spacing_mut().button_padding = egui::vec2(10.0, 4.0);
            ui.style_mut().text_styles.insert(egui::TextStyle::Body, egui::FontId::proportional(12.0));
            ui.style_mut().text_styles.insert(egui::TextStyle::Button, egui::FontId::proportional(11.5));
            ui.style_mut().text_styles.insert(egui::TextStyle::Monospace, egui::FontId::monospace(11.5));
            ui.visuals_mut().widgets.inactive.weak_bg_fill = palette.bg_button;
            ui.label(RichText::new("Keep a command ready to run again.").size(11.5).color(palette.text_muted));
            if let Some(error) = &state.error {
                ui.label(RichText::new(error).size(11.5).color(palette.danger));
            }
            ui.add_space(8.0);
            let body_height = (ui.available_height() - 40.0 - 2.0 * ui.spacing().item_spacing.y).max(0.0);
            egui::ScrollArea::vertical().id_salt(("command_modal_body", &state.id))
                .max_height(body_height).auto_shrink([false, false]).drag_to_scroll(false)
                .show(ui, |ui| {
                    // Command name
                    ui.label(RichText::new("Name *").size(12.0).strong());
                    ui.add(egui::TextEdit::singleline(&mut state.name).text_color(palette.text_secondary)
                        .margin(egui::vec2(8.0, 6.0)).min_size(egui::vec2(0.0, 30.0))
                        .clip_text(true).desired_width(ui.available_width())
                        .hint_text(RichText::new("e.g. Git status or disk usage").color(palette.text_muted)));
                    ui.add_space(8.0);
                    // Category and host scope stack when two columns cannot fit.
                    let columns = if ui.available_width() >= 420.0 { 2 } else { 1 };
                    ui.columns(columns, |cols| {
                        cols[0].vertical(|ui| {
                            ui.label(RichText::new("Category").size(12.0).strong());
                            ui.add(egui::TextEdit::singleline(&mut state.category).text_color(palette.text_secondary)
                                .margin(egui::vec2(8.0, 6.0)).min_size(egui::vec2(0.0, 30.0))
                                .clip_text(true).desired_width(ui.available_width())
                                .hint_text(RichText::new("General").color(palette.text_muted)));
                        });
                        cols[columns - 1].vertical(|ui| {
                            ui.label(RichText::new("Scope").size(12.0).strong());
                            let scope = state.host_id.as_ref().map_or_else(|| "Local PC".to_string(), |host| format!("Host: {}", host));
                            egui::Frame::none().fill(palette.bg_subtle).rounding(Rounding::same(8.0))
                                .inner_margin(egui::Margin::symmetric(8.0, 6.0)).show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.add(egui::Label::new(RichText::new(&scope).size(12.0).color(palette.text_secondary)).truncate()).hover_tip(&scope);
                                });
                        });
                    });
                    ui.add_space(8.0);
                    // Command string
                    ui.label(RichText::new("Command *").size(12.0).strong());
                    ui.add(egui::TextEdit::multiline(&mut state.command).code_editor()
                        .font(egui::TextStyle::Monospace).text_color(palette.text_secondary)
                        .margin(egui::vec2(8.0, 6.0)).min_size(egui::vec2(0.0, 64.0))
                        .desired_rows(3).desired_width(ui.available_width())
                        .hint_text(RichText::new("e.g. git status").color(palette.text_muted)));
                    ui.add_space(8.0);
                    // Description
                    ui.label(RichText::new("Description (optional)").size(12.0).strong());
                    ui.add(egui::TextEdit::singleline(&mut state.description).text_color(palette.text_secondary)
                        .margin(egui::vec2(8.0, 6.0)).min_size(egui::vec2(0.0, 30.0))
                        .clip_text(true).desired_width(ui.available_width())
                        .hint_text(RichText::new("What does this command do?").color(palette.text_muted)));
                    ui.add_space(8.0);
                    // External terminal option
                    egui::Frame::none().fill(palette.bg_subtle).rounding(Rounding::same(10.0))
                        .inner_margin(egui::Margin::same(8.0)).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.checkbox(&mut state.run_in_terminal,
                                RichText::new("Run in an external terminal").size(11.5).color(palette.text_primary))
                                .hover_tip("Required for full-screen terminal tools such as top, htop and vim.");
                            ui.label(RichText::new("Use for interactive tools such as htop, vim or nano.").size(10.5).color(palette.text_muted));
                        });
                });
            ui.add_space(10.0);
            // Action buttons stay outside the scrolling form.
            ui.horizontal(|ui| {
                ui.set_min_height(30.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let save = egui::Button::new(RichText::new(format!("{} Save command", crate::lucide::SAVE)).size(11.5).color(palette.accent_text))
                        .fill(palette.accent).stroke(Stroke::NONE).rounding(Rounding::same(8.0))
                        .min_size(egui::vec2(112.0, 30.0));
                    if ui.add(save).clicked() {
                        if state.name.trim().is_empty() {
                            state.error = Some("Command name cannot be empty".to_string());
                        } else if state.command.trim().is_empty() {
                            state.error = Some("Command string cannot be empty".to_string());
                        } else {
                            result = Some(SavedCommand {
                                id: state.id.clone(), name: state.name.trim().to_string(), command: state.command.trim().to_string(),
                                description: state.description.trim().to_string(),
                                category: if state.category.trim().is_empty() { "General".to_string() } else { state.category.trim().to_string() },
                                host_id: state.host_id.clone(), run_in_terminal: state.run_in_terminal,
                            });
                            state.open = false;
                            is_open = false;
                        }
                    }
                    let cancel = egui::Button::new(RichText::new("Cancel").size(11.5).color(palette.text_secondary))
                        .fill(palette.bg_button).stroke(Stroke::NONE).rounding(Rounding::same(8.0))
                        .min_size(egui::vec2(76.0, 30.0));
                    if ui.add(cancel).clicked() { is_open = false; }
                });
            });
        });
    if !window_open || !is_open {
        state.open = false;
    }
    result
}

// ═════════════════════════════════════════════════════════════════════════════
// SYSTEMD SERVICE CREATION MODAL
// ═════════════════════════════════════════════════════════════════════════════
#[derive(Debug, Clone, Default)]
pub struct NewServiceModalState {
    pub open: bool,
    pub def: NewServiceDefinition,
    pub error: Option<String>,
}

impl NewServiceModalState {
    pub fn open(&mut self) {
        self.open = true;
        self.def = NewServiceDefinition::default();
        self.error = None;
    }
}

pub fn render_new_service_modal(
    ctx: &Context,
    state: &mut NewServiceModalState,
    palette: &ThemePalette,
) -> Option<NewServiceDefinition> {
    if !state.open {
        return None;
    }
    if ctx.input(|input| input.key_pressed(Key::Escape)) {
        state.open = false;
        return None;
    }
    let mut result = None;
    let screen = ctx.screen_rect();
    let modal_w = 560.0_f32.min((screen.width() - 64.0).max(200.0));
    let max_h = 560.0_f32.min((screen.height() - 96.0).max(200.0));
    let mut window_open = state.open;
    let mut is_open = state.open;
    let dialog_id = egui::Id::new("new_systemd_service_modal_dialog");
    modal_backdrop(ctx, dialog_id);
    Window::new(RichText::new("New systemd service").size(17.0).strong())
        .id(dialog_id)
        .order(egui::Order::Foreground)
        .open(&mut window_open)
        .collapsible(false)
        .resizable(false)
        .movable(true)
        .default_pos(screen.center())
        .pivot(egui::Align2::CENTER_CENTER)
        .min_width(modal_w)
        .max_width(modal_w)
        .fixed_size(egui::vec2(modal_w, max_h))
        .frame(
            egui::Frame::none()
                .fill(palette.bg_card)
                .stroke(Stroke::NONE)
                .rounding(Rounding::same(14.0))
                .shadow(egui::epaint::Shadow {
                    offset: egui::vec2(0.0, 4.0),
                    blur: 16.0,
                    spread: 0.0,
                    color: Color32::from_black_alpha(120),
                })
                .inner_margin(egui::Margin::same(18.0)),
        )
        .show(ctx, |ui| {
            *ui.visuals_mut() = palette.egui_visuals();
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
            ui.spacing_mut().interact_size.y = 26.0;
            ui.spacing_mut().button_padding = egui::vec2(10.0, 4.0);
            ui.style_mut()
                .text_styles
                .insert(egui::TextStyle::Body, egui::FontId::proportional(12.0));
            ui.style_mut()
                .text_styles
                .insert(egui::TextStyle::Button, egui::FontId::proportional(11.5));
            ui.style_mut()
                .text_styles
                .insert(egui::TextStyle::Monospace, egui::FontId::monospace(11.5));
            ui.visuals_mut().widgets.inactive.weak_bg_fill = palette.bg_button;
            ui.label(
                RichText::new("Configure a service, then create and enable its unit.")
                    .size(11.5)
                    .color(palette.text_muted),
            );
            if let Some(error) = &state.error {
                ui.label(RichText::new(error).size(11.5).color(palette.danger));
            }
            ui.add_space(8.0);
            let body_height =
                (ui.available_height() - 40.0 - 2.0 * ui.spacing().item_spacing.y).max(0.0);
            egui::ScrollArea::vertical()
                .id_salt("new_service_form")
                .max_height(body_height)
                .auto_shrink([false, false])
                .drag_to_scroll(false)
                .show(ui, |ui| {
                    // Unit name
                    ui.label(RichText::new("Service unit name *").size(12.0).strong());
                    ui.add(
                        egui::TextEdit::singleline(&mut state.def.name)
                            .text_color(palette.text_secondary)
                            .margin(egui::vec2(8.0, 6.0))
                            .min_size(egui::vec2(0.0, 30.0))
                            .clip_text(true)
                            .desired_width(ui.available_width())
                            .hint_text(RichText::new("my-app.service").color(palette.text_muted)),
                    );
                    ui.add_space(8.0);
                    // Scope and restart policy stack on narrower displays.
                    let columns = if ui.available_width() >= 420.0 { 2 } else { 1 };
                    ui.columns(columns, |cols| {
                        cols[0].vertical(|ui| {
                            ui.label(RichText::new("Scope").size(12.0).strong());
                            egui::ComboBox::from_id_salt("service_scope_combo")
                                .selected_text(
                                    RichText::new(if state.def.is_user {
                                        "User (--user)"
                                    } else {
                                        "System"
                                    })
                                    .size(11.5)
                                    .color(palette.text_secondary),
                                )
                                .width(ui.available_width())
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(
                                        &mut state.def.is_user,
                                        true,
                                        "User (--user)",
                                    );
                                    ui.selectable_value(&mut state.def.is_user, false, "System");
                                });
                        });
                        cols[columns - 1].vertical(|ui| {
                            ui.label(RichText::new("Restart policy").size(12.0).strong());
                            egui::ComboBox::from_id_salt("service_restart_combo")
                                .selected_text(
                                    RichText::new(&state.def.restart)
                                        .size(11.5)
                                        .color(palette.text_secondary),
                                )
                                .width(ui.available_width())
                                .show_ui(ui, |ui| {
                                    for policy in ["always", "on-failure", "no"] {
                                        ui.selectable_value(
                                            &mut state.def.restart,
                                            policy.to_string(),
                                            policy,
                                        );
                                    }
                                });
                        });
                    });
                    ui.add_space(8.0);
                    // Description
                    ui.label(RichText::new("Description").size(12.0).strong());
                    ui.add(
                        egui::TextEdit::singleline(&mut state.def.description)
                            .text_color(palette.text_secondary)
                            .margin(egui::vec2(8.0, 6.0))
                            .min_size(egui::vec2(0.0, 30.0))
                            .clip_text(true)
                            .desired_width(ui.available_width())
                            .hint_text(
                                RichText::new("My background service").color(palette.text_muted),
                            ),
                    );
                    ui.add_space(8.0);
                    // ExecStart: executable and arguments
                    ui.label(RichText::new("ExecStart *").size(12.0).strong());
                    ui.add(
                        egui::TextEdit::singleline(&mut state.def.exec_start)
                            .font(egui::TextStyle::Monospace)
                            .text_color(palette.text_secondary)
                            .margin(egui::vec2(8.0, 6.0))
                            .min_size(egui::vec2(0.0, 30.0))
                            .clip_text(true)
                            .desired_width(ui.available_width())
                            .hint_text(
                                RichText::new("/usr/bin/python3 /home/user/app/server.py")
                                    .color(palette.text_muted),
                            ),
                    );
                    ui.add_space(8.0);
                    // Working directory
                    ui.label(
                        RichText::new("Working directory (optional)")
                            .size(12.0)
                            .strong(),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut state.def.working_dir)
                            .font(egui::TextStyle::Monospace)
                            .text_color(palette.text_secondary)
                            .margin(egui::vec2(8.0, 6.0))
                            .min_size(egui::vec2(0.0, 30.0))
                            .clip_text(true)
                            .desired_width(ui.available_width())
                            .hint_text(RichText::new("/home/user/app").color(palette.text_muted)),
                    );
                    ui.add_space(8.0);
                    // Environment
                    ui.label(RichText::new("Environment (optional)").size(12.0).strong());
                    ui.add(
                        egui::TextEdit::singleline(&mut state.def.environment)
                            .font(egui::TextStyle::Monospace)
                            .text_color(palette.text_secondary)
                            .margin(egui::vec2(8.0, 6.0))
                            .min_size(egui::vec2(0.0, 30.0))
                            .clip_text(true)
                            .desired_width(ui.available_width())
                            .hint_text(
                                RichText::new("PORT=8080 NODE_ENV=production")
                                    .color(palette.text_muted),
                            ),
                    );
                    ui.add_space(8.0);
                    // Generated preview remains read-only and selectable.
                    egui::CollapsingHeader::new(RichText::new("Preview unit file").size(11.5))
                        .id_salt("new_service_preview")
                        .show(ui, |ui| {
                            let preview = state.def.generate_service_content();
                            egui::ScrollArea::vertical()
                                .id_salt("new_service_preview_scroll")
                                .max_height(160.0)
                                .drag_to_scroll(false)
                                .show(ui, |ui| {
                                    ui.add(
                                        egui::TextEdit::multiline(&mut preview.as_str())
                                            .font(egui::TextStyle::Monospace)
                                            .text_color(palette.text_secondary)
                                            .desired_rows(6)
                                            .desired_width(ui.available_width()),
                                    );
                                });
                        });
                });
            ui.add_space(10.0);
            // Action buttons stay visible outside the scrolling form.
            ui.horizontal(|ui| {
                ui.set_min_height(30.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let create = egui::Button::new(
                        RichText::new(format!("{} Create & enable", crate::lucide::PLAY_FILLED))
                            .size(11.5)
                            .color(palette.accent_text),
                    )
                    .fill(palette.accent)
                    .stroke(Stroke::NONE)
                    .rounding(Rounding::same(8.0))
                    .min_size(egui::vec2(140.0, 30.0));
                    if ui.add(create).clicked() {
                        if state.def.name.trim().is_empty() {
                            state.error = Some("Service name cannot be empty".to_string());
                        } else if state.def.exec_start.trim().is_empty() {
                            state.error = Some("ExecStart cannot be empty".to_string());
                        } else {
                            result = Some(state.def.clone());
                            state.open = false;
                            is_open = false;
                        }
                    }
                    let cancel = egui::Button::new(
                        RichText::new("Cancel")
                            .size(11.5)
                            .color(palette.text_secondary),
                    )
                    .fill(palette.bg_button)
                    .stroke(Stroke::NONE)
                    .rounding(Rounding::same(8.0))
                    .min_size(egui::vec2(76.0, 30.0));
                    if ui.add(cancel).clicked() {
                        is_open = false;
                    }
                });
            });
        });
    if !window_open || !is_open {
        state.open = false;
    }
    result
}

#[derive(Debug, Clone, Default)]
pub struct RemoteStartServerModalState {
    pub open: bool,
    pub host_id: String,
    pub host_name: String,
    pub name: String,
    pub port: String,
    pub command: String,
    pub cwd: String,
    pub error: Option<String>,
}

impl RemoteStartServerModalState {
    pub fn open_for_host(&mut self, host: &crate::config::SshRemoteHost) {
        self.open = true;
        self.host_id = host.id.clone();
        self.host_name = host.name.clone();
        self.name.clear();
        self.port.clear();
        self.command.clear();
        self.cwd = host.remote_cwd.clone();
        self.error = None;
    }
}

#[derive(Debug, Clone)]
pub struct RemoteStartServerRequest {
    pub host_id: String,
    pub name: String,
    pub port: Option<u16>,
    pub command: String,
    pub cwd: String,
}

pub fn render_remote_start_server_modal(
    ctx: &Context,
    state: &mut RemoteStartServerModalState,
    palette: &ThemePalette,
) -> Option<RemoteStartServerRequest> {
    if !state.open {
        return None;
    }

    if ctx.input(|i| i.key_pressed(Key::Escape)) {
        state.open = false;
        return None;
    }

    let mut result = None;
    let title = "Start Remote Server";
    let screen = ctx.screen_rect();
    let modal_w = 560.0_f32.min((screen.width() - 48.0).max(200.0));
    let max_h = 640.0_f32.min((screen.height() - 60.0).max(200.0));
    let mut window_open = state.open;
    let mut is_open = state.open;
    let dialog_id = egui::Id::new("remote_start_server_modal_dialog");
    modal_backdrop(ctx, dialog_id);
    Window::new(RichText::new(title).size(17.0).strong())
        .id(dialog_id)
        .order(egui::Order::Foreground)
        .open(&mut window_open)
        .collapsible(false)
        .resizable(false)
        .movable(true)
        .default_pos(screen.center())
        .pivot(egui::Align2::CENTER_CENTER)
        .min_width(modal_w)
        .max_width(modal_w)
        .max_height(max_h)
        .frame(
            egui::Frame::none()
                .fill(palette.bg_card)
                .stroke(Stroke::NONE)
                .rounding(Rounding::same(14.0))
                .shadow(egui::epaint::Shadow {
                    offset: egui::vec2(0.0, 4.0),
                    blur: 16.0,
                    spread: 0.0,
                    color: Color32::from_black_alpha(120),
                })
                .inner_margin(egui::Margin::same(18.0)),
        )
        .show(ctx, |ui| {
            *ui.visuals_mut() = palette.egui_visuals();
            ui.spacing_mut().interact_size.y = 26.0;
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
            ui.spacing_mut().button_padding = egui::vec2(10.0, 4.0);
            ui.style_mut()
                .text_styles
                .insert(egui::TextStyle::Body, egui::FontId::proportional(12.0));
            ui.style_mut()
                .text_styles
                .insert(egui::TextStyle::Button, egui::FontId::proportional(11.5));
            ui.style_mut()
                .text_styles
                .insert(egui::TextStyle::Monospace, egui::FontId::monospace(11.5));
            ui.visuals_mut().widgets.inactive.weak_bg_fill = palette.bg_button;
            ui.visuals_mut().widgets.inactive.bg_fill = palette.bg_button;
            ui.visuals_mut().widgets.hovered.weak_bg_fill = palette.bg_card_active;
            ui.visuals_mut().widgets.active.weak_bg_fill = palette.accent_subtle;
            ui.add_space(4.0);

            egui::ScrollArea::vertical()
                .id_salt("remote_start_form")
                .max_height((max_h - 100.0).max(80.0))
                .show(ui, |ui| {
                    // Subtitle: Target host info
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Target Host:")
                                .size(11.0)
                                .color(palette.text_muted),
                        );
                        egui::Frame::none()
                            .fill(palette.accent_subtle)
                            .rounding(Rounding::same(8.0))
                            .inner_margin(egui::Margin::symmetric(8.0, 2.0))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(&state.host_name)
                                        .size(11.0)
                                        .strong()
                                        .color(palette.accent),
                                );
                            });
                    });
                    ui.add_space(4.0);

                    if let Some(ref err) = state.error {
                        egui::Frame::none()
                            .fill(palette.danger_subtle)
                            .rounding(Rounding::same(8.0))
                            .inner_margin(egui::Margin::symmetric(10.0, 6.0))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "{} {}",
                                        crate::lucide::ALERT_TRIANGLE,
                                        err
                                    ))
                                    .size(11.0)
                                    .color(palette.danger),
                                );
                            });
                        ui.add_space(4.0);
                    }

                    // Server Name
                    ui.label(
                        RichText::new("Server / Service Name:")
                            .size(11.5)
                            .strong()
                            .color(palette.text_primary),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut state.name)
                            .text_color(palette.text_secondary)
                            .margin(egui::vec2(8.0, 6.0))
                            .hint_text(
                                RichText::new("e.g. web-app, node-backend, nginx")
                                    .color(palette.text_muted),
                            )
                            .desired_width(ui.available_width()),
                    );
                    ui.add_space(4.0);

                    // Port (optional)
                    ui.label(
                        RichText::new("Port (optional):")
                            .size(11.5)
                            .strong()
                            .color(palette.text_primary),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut state.port)
                            .text_color(palette.text_secondary)
                            .margin(egui::vec2(8.0, 6.0))
                            .hint_text(RichText::new("e.g. 8080 or 3000").color(palette.text_muted))
                            .desired_width(ui.available_width()),
                    );
                    ui.add_space(4.0);

                    // Command
                    ui.label(
                        RichText::new("Launch Command:")
                            .size(11.5)
                            .strong()
                            .color(palette.text_primary),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut state.command)
                            .text_color(palette.text_secondary)
                            .margin(egui::vec2(8.0, 6.0))
                            .hint_text(
                                RichText::new("e.g. python3 -m http.server 8080 or npm run dev")
                                    .color(palette.text_muted),
                            )
                            .desired_width(ui.available_width()),
                    );
                    ui.add_space(4.0);

                    // Working directory
                    ui.label(
                        RichText::new("Working Directory:")
                            .size(11.5)
                            .strong()
                            .color(palette.text_primary),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut state.cwd)
                            .text_color(palette.text_secondary)
                            .margin(egui::vec2(8.0, 6.0))
                            .hint_text(
                                RichText::new("e.g. /var/www or ~/projects/app")
                                    .color(palette.text_muted),
                            )
                            .desired_width(ui.available_width()),
                    );
                    ui.add_space(14.0);
                });
            // Buttons
            ui.horizontal(|ui| {
                let btn_cancel = egui::Button::new(
                    RichText::new("Cancel")
                        .size(12.0)
                        .color(palette.text_secondary),
                )
                .fill(palette.bg_button)
                .stroke(Stroke::NONE)
                .rounding(Rounding::same(8.0))
                .min_size(egui::vec2(75.0, 28.0));
                if ui.add(btn_cancel).clicked() {
                    state.open = false;
                    is_open = false;
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let btn_start = egui::Button::new(
                        RichText::new(format!("{} Start Server", crate::lucide::PLAY))
                            .size(12.0)
                            .strong()
                            .color(palette.accent_text),
                    )
                    .fill(palette.accent)
                    .rounding(Rounding::same(8.0))
                    .min_size(egui::vec2(120.0, 28.0));

                    if ui.add(btn_start).clicked() {
                        let cmd_trimmed = state.command.trim();
                        if cmd_trimmed.is_empty() {
                            state.error = Some("Launch Command cannot be empty".to_string());
                        } else {
                            let name = if state.name.trim().is_empty() {
                                if let Ok(p) = state.port.trim().parse::<u16>() {
                                    format!("port_{}", p)
                                } else {
                                    cmd_trimmed
                                        .split_whitespace()
                                        .next()
                                        .unwrap_or("remote_server")
                                        .to_string()
                                }
                            } else {
                                state.name.trim().to_string()
                            };

                            let parsed_port = state.port.trim().parse::<u16>().ok();

                            result = Some(RemoteStartServerRequest {
                                host_id: state.host_id.clone(),
                                name,
                                port: parsed_port,
                                command: cmd_trimmed.to_string(),
                                cwd: state.cwd.trim().to_string(),
                            });
                            state.open = false;
                            is_open = false;
                        }
                    }
                });
            });
        });

    if !is_open || !window_open {
        state.open = false;
    }

    result
}

// ═════════════════════════════════════════════════════════════════════════════
// SUDO / ROOT PASSWORD MODAL (Ask for sudo password when scripts require it)
// ═════════════════════════════════════════════════════════════════════════════

#[derive(Debug, Clone, Default)]
pub struct SudoModalState {
    pub open: bool,
    pub script: Option<CustomScript>,
    pub host_id: Option<String>,
    pub host_name: Option<String>,
    pub password: String,
    pub show_password: bool,
    pub error: Option<String>,
    pub auto_focus_requested: bool,
}

impl SudoModalState {
    pub fn open_for_script(&mut self, script: CustomScript, host: Option<&SshRemoteHost>) {
        self.open = true;
        self.script = Some(script);
        self.host_id = host.map(|h| h.id.clone());
        self.host_name = host.map(|h| format!("{}@{}:{}", h.user, h.host, h.port));
        self.password.clear();
        self.show_password = false;
        self.error = None;
        self.auto_focus_requested = true;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.script = None;
        self.host_id = None;
        self.host_name = None;
        self.password.clear();
        self.error = None;
        self.auto_focus_requested = false;
    }
}

pub fn render_sudo_modal(
    ctx: &Context,
    state: &mut SudoModalState,
    palette: &ThemePalette,
) -> Option<(CustomScript, Option<String>, String)> {
    if !state.open {
        return None;
    }

    let mut result = None;
    let title = format!("{} Superuser Authentication", crate::lucide::LOCK);

    let screen = ctx.screen_rect();
    let modal_w = 460.0_f32.min(screen.width() - 40.0).max(340.0);

    let mut is_open = state.open;
    let window_id = egui::Id::new("sudo_password_modal_dialog");
    let drag_offset = ctx
        .data(|d| d.get_temp::<egui::Vec2>(window_id.with("modal_drag_offset")))
        .unwrap_or_default();

    let mut submit_requested = false;

    if ctx.input(|i| i.key_pressed(Key::Escape)) {
        is_open = false;
    }

    Window::new(&title)
        .id(window_id)
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .movable(false)
        .current_pos(screen.center() + drag_offset)
        .pivot(egui::Align2::CENTER_CENTER)
        .min_width(modal_w)
        .max_width(modal_w)
        .frame(
            egui::Frame::none()
                .fill(Color32::from_rgb(17, 19, 27))
                .stroke(Stroke::new(1.0_f32, Color32::from_rgb(34, 38, 54)))
                .rounding(Rounding::same(16.0))
                .shadow(egui::epaint::Shadow {
                    offset: egui::vec2(0.0, 8.0),
                    blur: 24.0,
                    spread: 0.0,
                    color: Color32::from_black_alpha(180),
                })
                .inner_margin(egui::Margin::symmetric(16.0, 14.0)),
        )
        .show(ctx, |ui| {
            render_modal_titlebar(ui, &title, &mut is_open);
            ui.add_space(10.0);

            let script_name = state
                .script
                .as_ref()
                .map(|s| s.name.as_str())
                .unwrap_or("Script");
            let target_desc = if let Some(ref h) = state.host_name {
                format!("Target Host: {}", h)
            } else {
                "Target: Local Machine".to_string()
            };

            egui::Frame::none()
                .fill(Color32::from_rgb(24, 27, 39))
                .stroke(Stroke::new(1.0_f32, Color32::from_rgb(38, 43, 62)))
                .rounding(Rounding::same(10.0))
                .inner_margin(egui::Margin::symmetric(12.0, 10.0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(crate::lucide::SHIELD)
                                .size(22.0)
                                .color(palette.accent),
                        );
                        ui.add_space(6.0);
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new(format!(
                                    "'{}' requires sudo / root privileges",
                                    script_name
                                ))
                                .size(12.5)
                                .strong()
                                .color(palette.text_primary),
                            );
                            ui.label(
                                RichText::new(target_desc)
                                    .size(11.0)
                                    .color(Color32::from_rgb(99, 102, 241)),
                            );
                        });
                    });
                });

            ui.add_space(10.0);

            if let Some(err) = &state.error {
                egui::Frame::none()
                    .fill(Color32::from_rgb(45, 18, 24))
                    .stroke(Stroke::new(1.0_f32, Color32::from_rgb(150, 30, 45)))
                    .rounding(Rounding::same(8.0))
                    .inner_margin(egui::Margin::symmetric(10.0, 6.0))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(crate::lucide::X)
                                    .size(12.0)
                                    .color(palette.danger),
                            );
                            ui.label(RichText::new(err).size(11.5).color(palette.danger));
                        });
                    });
                ui.add_space(8.0);
            }

            ui.label(
                RichText::new("Enter Sudo Password:")
                    .size(12.0)
                    .strong()
                    .color(palette.text_primary),
            );
            ui.add_space(4.0);

            let text_edit_response = ui
                .horizontal(|ui| {
                    let avail_w = (ui.available_width() - 36.0).max(100.0);
                    let text_edit = egui::TextEdit::singleline(&mut state.password)
                        .password(!state.show_password)
                        .hint_text("Enter root/sudo password...")
                        .desired_width(avail_w);
                    let resp = ui.add(text_edit);
                    if state.auto_focus_requested {
                        resp.request_focus();
                        state.auto_focus_requested = false;
                    }

                    let eye_btn = egui::Button::new(
                        RichText::new(if state.show_password {
                            crate::lucide::EYE_OFF
                        } else {
                            crate::lucide::EYE
                        })
                        .size(12.0),
                    )
                    .fill(Color32::from_rgb(30, 34, 48))
                    .rounding(Rounding::same(6.0));
                    if ui
                        .add(eye_btn)
                        .hover_tip("Toggle password visibility")
                        .clicked()
                    {
                        state.show_password = !state.show_password;
                    }

                    resp
                })
                .inner;

            if text_edit_response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                submit_requested = true;
            }

            ui.add_space(6.0);
            ui.label(
                RichText::new(format!(
                    "{} Password is securely provided via askpass helper and not saved.",
                    crate::lucide::LOCK
                ))
                .size(10.5)
                .color(palette.text_muted),
            );

            ui.add_space(14.0);

            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let btn_submit = egui::Button::new(
                        RichText::new(format!("{} Authenticate & Run", crate::lucide::PLAY))
                            .size(12.0)
                            .strong()
                            .color(Color32::WHITE),
                    )
                    .fill(Color32::from_rgb(16, 185, 129))
                    .rounding(Rounding::same(8.0))
                    .min_size(egui::vec2(150.0, 30.0));

                    if ui.add(btn_submit).clicked() {
                        submit_requested = true;
                    }

                    let btn_cancel = egui::Button::new(
                        RichText::new("Cancel").size(12.0).color(palette.text_muted),
                    )
                    .fill(Color32::from_rgb(30, 34, 48))
                    .rounding(Rounding::same(8.0))
                    .min_size(egui::vec2(80.0, 30.0));

                    if ui.add(btn_cancel).clicked() {
                        is_open = false;
                        state.open = false;
                    }
                });
            });
        });

    if submit_requested {
        if state.password.trim().is_empty() {
            state.error = Some("Password cannot be empty.".to_string());
        } else if let Some(script) = state.script.clone() {
            if state.host_id.is_none() {
                // Local script: validate password locally
                match crate::scripts::validate_local_sudo_password(&state.password) {
                    Ok(()) => {
                        result = Some((script, None, state.password.clone()));
                        state.open = false;
                        is_open = false;
                    }
                    Err(err) => {
                        state.error = Some(err);
                    }
                }
            } else {
                // Remote script: pass password directly to remote SSH execution
                result = Some((script, state.host_id.clone(), state.password.clone()));
                state.open = false;
                is_open = false;
            }
        }
    }

    if !is_open {
        state.close();
    }

    result
}

#[derive(Debug, Clone, Default)]
pub struct RemoteRebootModalState {
    pub open: bool,
    pub host: Option<SshRemoteHost>,
    pub password: String,
    pub show_password: bool,
    pub auto_focus_requested: bool,
    pub error: Option<String>,
}

impl RemoteRebootModalState {
    pub fn open_for_host(&mut self, host: &SshRemoteHost) {
        self.open = true;
        self.host = Some(host.clone());
        self.password = host.password.clone();
        self.show_password = false;
        self.auto_focus_requested = true;
        self.error = None;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.host = None;
        self.password.clear();
        self.error = None;
    }
}

pub fn render_remote_reboot_modal(
    ctx: &Context,
    state: &mut RemoteRebootModalState,
    palette: &ThemePalette,
) -> Option<(SshRemoteHost, String)> {
    if !state.open {
        return None;
    }

    let host = match &state.host {
        Some(h) => h.clone(),
        None => return None,
    };

    let mut result = None;
    let title = format!("{} Restart Remote Device", crate::lucide::REFRESH_CW);

    let screen = ctx.screen_rect();
    let modal_w = 460.0_f32.min(screen.width() - 40.0).max(340.0);

    let mut is_open = state.open;
    let window_id = egui::Id::new("remote_reboot_modal_dialog");
    let drag_offset = ctx
        .data(|d| d.get_temp::<egui::Vec2>(window_id.with("modal_drag_offset")))
        .unwrap_or_default();

    let mut submit_requested = false;

    if ctx.input(|i| i.key_pressed(Key::Escape)) {
        is_open = false;
    }

    Window::new(&title)
        .id(window_id)
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .movable(false)
        .current_pos(screen.center() + drag_offset)
        .pivot(egui::Align2::CENTER_CENTER)
        .min_width(modal_w)
        .max_width(modal_w)
        .frame(
            egui::Frame::none()
                .fill(Color32::from_rgb(17, 19, 27))
                .stroke(Stroke::new(1.0_f32, Color32::from_rgb(55, 25, 30)))
                .rounding(Rounding::same(16.0))
                .shadow(egui::epaint::Shadow {
                    offset: egui::vec2(0.0, 8.0),
                    blur: 24.0,
                    spread: 0.0,
                    color: Color32::from_black_alpha(180),
                })
                .inner_margin(egui::Margin::symmetric(18.0, 16.0)),
        )
        .show(ctx, |ui| {
            render_modal_titlebar(ui, &title, &mut is_open);
            ui.add_space(10.0);

            // Warning Banner (Deep crimson / danger)
            egui::Frame::none()
                .fill(Color32::from_rgb(38, 18, 24))
                .stroke(Stroke::new(1.0_f32, Color32::from_rgb(120, 28, 40)))
                .rounding(Rounding::same(10.0))
                .inner_margin(egui::Margin::symmetric(12.0, 10.0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(crate::lucide::ALERT_TRIANGLE).size(22.0).color(Color32::from_rgb(248, 113, 113)));
                        ui.add_space(6.0);
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new(format!("Reboot '{}'?", host.name))
                                    .size(13.0)
                                    .strong()
                                    .color(Color32::WHITE),
                            );
                            ui.label(
                                RichText::new(format!("ssh://{}@{}:{}", host.user, host.host, host.port))
                                    .size(11.0)
                                    .monospace()
                                    .color(Color32::from_rgb(248, 113, 113)),
                            );
                        });
                    });
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new("Warning: Restarting will terminate all running services and active SSH connections. The device will be unavailable until reboot completes.")
                            .size(11.0)
                            .color(Color32::from_rgb(203, 213, 225)),
                    );
                });

            ui.add_space(12.0);

            if let Some(err) = &state.error {
                egui::Frame::none()
                    .fill(Color32::from_rgb(45, 18, 24))
                    .stroke(Stroke::new(1.0_f32, Color32::from_rgb(150, 30, 45)))
                    .rounding(Rounding::same(8.0))
                    .inner_margin(egui::Margin::symmetric(10.0, 6.0))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(crate::lucide::X).size(12.0).color(palette.danger));
                            ui.label(RichText::new(err).size(11.5).color(palette.danger));
                        });
                    });
                ui.add_space(8.0);
            }

            ui.label(
                RichText::new(format!("SSH / Sudo Password for {}:", host.user))
                    .size(12.0)
                    .strong()
                    .color(palette.text_primary),
            );
            ui.add_space(4.0);

            let text_edit_response = ui.horizontal(|ui| {
                let avail_w = (ui.available_width() - 36.0).max(100.0);
                let text_edit = egui::TextEdit::singleline(&mut state.password)
                    .password(!state.show_password)
                    .hint_text("Enter SSH / sudo password...")
                    .desired_width(avail_w);
                let resp = ui.add(text_edit);
                if state.auto_focus_requested {
                    resp.request_focus();
                    state.auto_focus_requested = false;
                }

                let eye_btn = egui::Button::new(
                    RichText::new(if state.show_password { crate::lucide::EYE_OFF } else { crate::lucide::EYE }).size(12.0),
                )
                .fill(Color32::from_rgb(30, 34, 48))
                .rounding(Rounding::same(6.0));
                if ui.add(eye_btn).hover_tip("Toggle password visibility").clicked() {
                    state.show_password = !state.show_password;
                }

                resp
            }).inner;

            if text_edit_response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                submit_requested = true;
            }

            ui.add_space(6.0);
            ui.label(
                RichText::new(format!("{} Password will be piped to sudo reboot on the remote host.", crate::lucide::LOCK))
                    .size(10.5)
                    .color(palette.text_muted),
            );

            ui.add_space(16.0);

            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let btn_submit = egui::Button::new(
                        RichText::new(format!("{} Restart Device", crate::lucide::REFRESH_CW))
                            .size(12.0)
                            .strong()
                            .color(Color32::WHITE),
                    )
                    .fill(Color32::from_rgb(220, 38, 38))
                    .rounding(Rounding::same(8.0))
                    .min_size(egui::vec2(140.0, 30.0));

                    if ui.add(btn_submit).hover_tip("Reboot the remote machine now").clicked() {
                        submit_requested = true;
                    }

                    let btn_cancel = egui::Button::new(
                        RichText::new("Cancel")
                            .size(12.0)
                            .color(palette.text_muted),
                    )
                    .fill(Color32::from_rgb(30, 34, 48))
                    .rounding(Rounding::same(8.0))
                    .min_size(egui::vec2(80.0, 30.0));

                    if ui.add(btn_cancel).clicked() {
                        is_open = false;
                    }
                });
            });
        });

    if !is_open {
        state.close();
        return None;
    }

    if submit_requested {
        if state.password.trim().is_empty() {
            state.error =
                Some("Password is required to authorize sudo reboot on remote device.".to_string());
        } else {
            result = Some((host, state.password.clone()));
            state.close();
        }
    }

    result
}

#[derive(Debug, Clone, Default)]
pub struct RemoteShutdownModalState {
    pub open: bool,
    pub host: Option<SshRemoteHost>,
    pub password: String,
    pub show_password: bool,
    pub auto_focus_requested: bool,
    pub error: Option<String>,
}

impl RemoteShutdownModalState {
    pub fn open_for_host(&mut self, host: &SshRemoteHost) {
        self.open = true;
        self.host = Some(host.clone());
        self.password = host.password.clone();
        self.show_password = false;
        self.auto_focus_requested = true;
        self.error = None;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.host = None;
        self.password.clear();
        self.error = None;
    }
}

pub fn render_remote_shutdown_modal(
    ctx: &Context,
    state: &mut RemoteShutdownModalState,
    palette: &ThemePalette,
) -> Option<(SshRemoteHost, String)> {
    if !state.open {
        return None;
    }

    let host = match &state.host {
        Some(h) => h.clone(),
        None => return None,
    };

    let mut result = None;
    let title = format!("{} Shut Down Remote Device", crate::lucide::POWER);

    let screen = ctx.screen_rect();
    let modal_w = 460.0_f32.min(screen.width() - 40.0).max(340.0);

    let mut is_open = state.open;
    let window_id = egui::Id::new("remote_shutdown_modal_dialog");
    let drag_offset = ctx
        .data(|d| d.get_temp::<egui::Vec2>(window_id.with("modal_drag_offset")))
        .unwrap_or_default();

    let mut submit_requested = false;

    if ctx.input(|i| i.key_pressed(Key::Escape)) {
        is_open = false;
    }

    Window::new(&title)
        .id(window_id)
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .movable(false)
        .current_pos(screen.center() + drag_offset)
        .pivot(egui::Align2::CENTER_CENTER)
        .min_width(modal_w)
        .max_width(modal_w)
        .frame(
            egui::Frame::none()
                .fill(Color32::from_rgb(17, 19, 27))
                .stroke(Stroke::new(1.0_f32, Color32::from_rgb(55, 25, 30)))
                .rounding(Rounding::same(16.0))
                .shadow(egui::epaint::Shadow {
                    offset: egui::vec2(0.0, 8.0),
                    blur: 24.0,
                    spread: 0.0,
                    color: Color32::from_black_alpha(180),
                })
                .inner_margin(egui::Margin::symmetric(18.0, 16.0)),
        )
        .show(ctx, |ui| {
            render_modal_titlebar(ui, &title, &mut is_open);
            ui.add_space(10.0);

            // Warning Banner (Deep crimson / danger)
            egui::Frame::none()
                .fill(Color32::from_rgb(38, 18, 24))
                .stroke(Stroke::new(1.0_f32, Color32::from_rgb(120, 28, 40)))
                .rounding(Rounding::same(10.0))
                .inner_margin(egui::Margin::symmetric(12.0, 10.0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(crate::lucide::ALERT_TRIANGLE).size(22.0).color(Color32::from_rgb(248, 113, 113)));
                        ui.add_space(6.0);
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new(format!("Power Off '{}'?", host.name))
                                    .size(13.0)
                                    .strong()
                                    .color(Color32::WHITE),
                            );
                            ui.label(
                                RichText::new(format!("ssh://{}@{}:{}", host.user, host.host, host.port))
                                    .size(11.0)
                                    .monospace()
                                    .color(Color32::from_rgb(248, 113, 113)),
                            );
                        });
                    });
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new("Warning: Shutting down will completely power off the remote system. You will not be able to reconnect remotely until it is manually turned back on or started via Wake-on-LAN.")
                            .size(11.0)
                            .color(Color32::from_rgb(203, 213, 225)),
                    );
                });

            ui.add_space(12.0);

            if let Some(err) = &state.error {
                egui::Frame::none()
                    .fill(Color32::from_rgb(45, 18, 24))
                    .stroke(Stroke::new(1.0_f32, Color32::from_rgb(150, 30, 45)))
                    .rounding(Rounding::same(8.0))
                    .inner_margin(egui::Margin::symmetric(10.0, 6.0))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(crate::lucide::X).size(12.0).color(palette.danger));
                            ui.label(RichText::new(err).size(11.5).color(palette.danger));
                        });
                    });
                ui.add_space(8.0);
            }

            ui.label(
                RichText::new(format!("SSH / Sudo Password for {}:", host.user))
                    .size(12.0)
                    .strong()
                    .color(palette.text_primary),
            );
            ui.add_space(4.0);

            let text_edit_response = ui.horizontal(|ui| {
                let avail_w = (ui.available_width() - 36.0).max(100.0);
                let text_edit = egui::TextEdit::singleline(&mut state.password)
                    .password(!state.show_password)
                    .hint_text("Enter SSH / sudo password...")
                    .desired_width(avail_w);
                let resp = ui.add(text_edit);
                if state.auto_focus_requested {
                    resp.request_focus();
                    state.auto_focus_requested = false;
                }

                let eye_btn = egui::Button::new(
                    RichText::new(if state.show_password { crate::lucide::EYE_OFF } else { crate::lucide::EYE }).size(12.0),
                )
                .fill(Color32::from_rgb(30, 34, 48))
                .rounding(Rounding::same(6.0));
                if ui.add(eye_btn).hover_tip("Toggle password visibility").clicked() {
                    state.show_password = !state.show_password;
                }

                resp
            }).inner;

            if text_edit_response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                submit_requested = true;
            }

            ui.add_space(6.0);
            ui.label(
                RichText::new(format!("{} Password will be piped to sudo poweroff on the remote host.", crate::lucide::LOCK))
                    .size(10.5)
                    .color(palette.text_muted),
            );

            ui.add_space(16.0);

            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let btn_submit = egui::Button::new(
                        RichText::new(format!("{} Shut Down", crate::lucide::POWER))
                            .size(12.0)
                            .strong()
                            .color(Color32::WHITE),
                    )
                    .fill(Color32::from_rgb(185, 28, 28))
                    .rounding(Rounding::same(8.0))
                    .min_size(egui::vec2(140.0, 30.0));

                    if ui.add(btn_submit).hover_tip("Power off the remote machine now").clicked() {
                        submit_requested = true;
                    }

                    let btn_cancel = egui::Button::new(
                        RichText::new("Cancel")
                            .size(12.0)
                            .color(palette.text_muted),
                    )
                    .fill(Color32::from_rgb(30, 34, 48))
                    .rounding(Rounding::same(8.0))
                    .min_size(egui::vec2(80.0, 30.0));

                    if ui.add(btn_cancel).clicked() {
                        is_open = false;
                    }
                });
            });
        });

    if !is_open {
        state.close();
        return None;
    }

    if submit_requested {
        if state.password.trim().is_empty() {
            state.error = Some(
                "Password is required to authorize sudo poweroff on remote device.".to_string(),
            );
        } else {
            result = Some((host, state.password.clone()));
            state.close();
        }
    }

    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_apply_json_snippet_user_mcp_format() {
        let mut modal = AddEditModalState::default();
        let snippet = r#"{
  "servers": {
    "stitch": {
      "type": "http",
      "url": "https://stitch.googleapis.com/mcp",
      "headers": {
        "X-Goog-Api-Key": "YOUR_API_KEY"
      }
    }
  }
}"#;
        let res = modal.apply_json_snippet(snippet);
        assert!(res.is_ok(), "apply_json_snippet should succeed");
        assert_eq!(modal.key, "stitch");
        assert_eq!(modal.name, "Stitch");
        assert_eq!(modal.server_type, "http");
        assert_eq!(modal.url, "https://stitch.googleapis.com/mcp");
        assert_eq!(modal.group, "MCP");
        assert_eq!(modal.headers.len(), 1);
        assert_eq!(modal.headers[0].0, "X-Goog-Api-Key");
        assert_eq!(modal.headers[0].1, "YOUR_API_KEY");
        assert!(modal.command.contains("curl -i"));
        assert!(modal.command.contains("X-Goog-Api-Key"));

        let cfg = modal
            .to_server_config()
            .expect("Should convert to ServerConfig");
        assert_eq!(cfg.key, "stitch");
        assert_eq!(cfg.server_type.as_deref(), Some("http"));
        assert_eq!(
            cfg.url.as_deref(),
            Some("https://stitch.googleapis.com/mcp")
        );
        assert_eq!(cfg.group, "MCP");
    }

    #[test]
    fn editing_remote_pc_requires_a_change_to_save() {
        let host = serde_json::from_str(r#"{"id":"test","host":"example.test","name":"Test","vnc":{"enabled":true,"port":5900}}"#).unwrap();
        let mut state = SshHostModalState::default();
        state.open_edit(&host);
        assert!(!state.has_changes(&state.host_for_save()));

        state.vnc_port_text = "5901".into();
        assert!(state.has_changes(&state.host_for_save()));
        state.vnc_port_text = "5900".into();
        assert!(!state.has_changes(&state.host_for_save()));

        state.name = "Renamed".into();
        let saved = state.host_for_save();
        state.refresh_saved_profiles(&saved);
        assert!(!state.has_changes(&state.host_for_save()));

        state.rdp_password.value.push_str("changed");
        assert!(state.has_changes(&state.host_for_save()));
        state.clear_desktop_passwords();
        assert!(!state.has_changes(&state.host_for_save()));
    }

    #[test]
    fn test_sudo_modal_state() {
        let mut modal = SudoModalState::default();
        let script = CustomScript {
            id: "s1".to_string(),
            name: "Test Sudo".to_string(),
            script: "sudo apt update".to_string(),
            shell: "bash".to_string(),
            cwd: "".to_string(),
            autostart: false,
            host_id: None,
        };

        modal.open_for_script(script.clone(), None);
        assert!(modal.open);
        assert_eq!(
            modal.script.as_ref().map(|s| s.name.as_str()),
            Some("Test Sudo")
        );
        assert_eq!(modal.host_id, None);
        assert!(modal.password.is_empty());
        assert!(modal.auto_focus_requested);

        modal.close();
        assert!(!modal.open);
        assert!(modal.script.is_none());
    }

    #[test]
    fn reopening_ssh_host_modal_discards_previous_probe() {
        let mut modal = SshHostModalState::default();
        modal.open_add();
        let (sender, receiver) = std::sync::mpsc::channel();
        modal.pending_test = Some(receiver);

        modal.open_add();

        assert!(sender
            .send(Ok("Connected to previous host".into()))
            .is_err());
        assert!(modal.test_result.is_none());
    }

    #[test]
    fn test_remote_reboot_modal_state() {
        let mut modal = RemoteRebootModalState::default();
        let host = SshRemoteHost {
            id: "host-1".to_string(),
            name: "My Server".to_string(),
            user: "root".to_string(),
            host: "192.168.1.100".to_string(),
            port: 22,
            key_path: "".to_string(),
            password: "saved_pass".to_string(),
            credential_ref: None,
            remote_cwd: "".to_string(),
            use_agent: true,
            strict_host_key: false,
            rdp: None,
            vnc: None,
        };
        modal.open_for_host(&host);
        assert!(modal.open);
        assert_eq!(
            modal.host.as_ref().map(|h| h.name.as_str()),
            Some("My Server")
        );
        assert_eq!(modal.password, "saved_pass");
        assert!(modal.auto_focus_requested);

        modal.close();
        assert!(!modal.open);
        assert!(modal.host.is_none());
        assert!(modal.password.is_empty());
    }

    #[test]
    fn test_remote_shutdown_modal_state() {
        let mut modal = RemoteShutdownModalState::default();
        let host = SshRemoteHost {
            id: "host-1".to_string(),
            name: "My Server".to_string(),
            user: "admin".to_string(),
            host: "192.168.1.50".to_string(),
            port: 22,
            key_path: "".to_string(),
            password: "saved_pass".to_string(),
            credential_ref: None,
            remote_cwd: "".to_string(),
            use_agent: true,
            strict_host_key: false,
            rdp: None,
            vnc: None,
        };
        modal.open_for_host(&host);
        assert!(modal.open);
        assert_eq!(
            modal.host.as_ref().map(|h| h.name.as_str()),
            Some("My Server")
        );
        assert_eq!(modal.password, "saved_pass");
        assert!(modal.auto_focus_requested);

        modal.close();
        assert!(!modal.open);
        assert!(modal.host.is_none());
        assert!(modal.password.is_empty());
    }

    #[test]
    fn test_server_templates_catalog() {
        assert!(
            SERVER_TEMPLATES.len() >= 30,
            "Template catalog should have at least 30 templates, found {}",
            SERVER_TEMPLATES.len()
        );

        let names: Vec<&str> = SERVER_TEMPLATES.iter().map(|t| t.name).collect();
        assert!(
            names.iter().any(|n| n.contains("Firebase")),
            "Catalog must contain Firebase template"
        );
        assert!(
            names.iter().any(|n| n.contains("PostgreSQL")),
            "Catalog must contain PostgreSQL template"
        );
        assert!(
            names.iter().any(|n| n.contains("MySQL")),
            "Catalog must contain MySQL template"
        );
        assert!(
            names.iter().any(|n| n.contains("MariaDB")),
            "Catalog must contain MariaDB template"
        );

        for (idx, tpl) in SERVER_TEMPLATES.iter().enumerate() {
            assert!(
                !tpl.name.trim().is_empty(),
                "Template name cannot be empty at {}",
                idx
            );
            assert!(
                !tpl.command.trim().is_empty(),
                "Template command cannot be empty for {}",
                tpl.name
            );
            assert!(
                !tpl.group.trim().is_empty(),
                "Template group cannot be empty for {}",
                tpl.name
            );

            let mut modal = AddEditModalState::default();
            modal.open_new();
            modal.apply_template(idx + 1);

            assert_eq!(modal.name, tpl.name);
            assert_eq!(modal.command, tpl.command);
            assert_eq!(modal.stop_command, tpl.stop_command);
            assert_eq!(modal.port_str, tpl.port.to_string());
            assert_eq!(modal.group, tpl.group);
            assert!(
                !modal.key.is_empty(),
                "Key must not be empty after template apply: {}",
                tpl.name
            );

            let config_res = modal.to_server_config();
            assert!(
                config_res.is_ok(),
                "Template {} must convert to a valid ServerConfig: {:?}",
                tpl.name,
                config_res.err()
            );
        }
    }

    #[test]
    fn test_server_dialog_render_preserves_configuration() {
        for mode in [
            crate::theme::ThemeMode::Dark,
            crate::theme::ThemeMode::Light,
        ] {
            for size in [egui::vec2(800.0, 700.0), egui::vec2(360.0, 480.0)] {
                let ctx = egui::Context::default();
                let palette = mode.palette();
                ctx.set_visuals(palette.egui_visuals());
                let mut state = AddEditModalState::default();
                state.open_new();
                state.key = "ui_example".into();
                state.name = "Example".into();
                state.command = "npm run dev".into();
                state.port_str = "8080".into();
                state.env_text = "EXAMPLE=value".into();
                state.actions.push(("Build".into(), "npm run build".into()));
                state
                    .links
                    .push(("Local".into(), "http://localhost:8080".into()));
                state.autostart = true;
                state.auto_restart = true;
                state.own_console = true;
                let expected = serde_json::to_value(state.to_server_config().unwrap()).unwrap();
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    ..Default::default()
                };
                let _ = ctx.run(input, |ctx| {
                    assert!(matches!(
                        render_add_edit_modal(ctx, &mut state, &palette),
                        ModalAction::None
                    ));
                });
                assert_eq!(
                    serde_json::to_value(state.to_server_config().unwrap()).unwrap(),
                    expected
                );
                assert!(state.open);
            }
        }
    }

    #[test]
    fn test_modal_input_visuals_light_grey() {
        let ctx = egui::Context::default();
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let mut is_open = true;
                render_modal_titlebar(ui, "Test Modal", &mut is_open);
                let visuals = ui.visuals();

                // Input typed text must render in light grey
                let text_color = visuals
                    .override_text_color
                    .expect("override_text_color must be set");
                assert!(
                    text_color.r() >= 200 && text_color.g() >= 200 && text_color.b() >= 200,
                    "Input text color must be light grey, got {:?}",
                    text_color
                );

                // Placeholders (weak_text_color) must also render in light grey
                let weak_color = visuals.weak_text_color();
                assert!(
                    weak_color.r() >= 180 && weak_color.g() >= 180 && weak_color.b() >= 180,
                    "Placeholder text color must be light grey, got {:?}",
                    weak_color
                );

                // Inactive and noninteractive strokes must be light grey
                assert!(visuals.widgets.inactive.fg_stroke.color.r() >= 190);
                assert!(visuals.widgets.noninteractive.fg_stroke.color.r() >= 190);
            });
        });
    }
}
