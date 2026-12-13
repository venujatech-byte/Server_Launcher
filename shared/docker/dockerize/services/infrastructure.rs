//! Packaged services inherit the vendor entrypoint and never copy a host data directory.

use super::{Profile, Setup};

pub(super) fn profile(command: &str) -> Option<Profile> {
    let service = |name, base, port, cmd| Profile::new(name, base, port, Setup::Service, cmd);
    let stack = |name, note| Profile::new(name, "Docker Compose", 0, Setup::Stack, "").note(note);
    Some(match command {
        "postgres -D ./data" => service("PostgreSQL", "postgres:17", 5432, "")
            .note("Set POSTGRES_PASSWORD when creating the container. Mount a new volume at /var/lib/postgresql/data."),
        "mysqld --console" => service("MySQL", "mysql:8.4", 3306, "")
            .note("Set MYSQL_ROOT_PASSWORD at runtime and mount a volume at /var/lib/mysql."),
        "mariadbd --console" => service("MariaDB", "mariadb:11.4", 3306, "")
            .note("Set MARIADB_ROOT_PASSWORD at runtime and mount a volume at /var/lib/mysql."),
        "redis-server" => service("Redis", "redis:7-alpine", 6379, "")
            .note("Uses Redis defaults. Mount /data for persistence and configure authentication before sharing."),
        "mongod --dbpath ./data/db" => service("MongoDB", "mongo:8", 27017, "")
            .note("Mount /data/db and set the root username and password at runtime."),
        "./pocketbase serve --http 0.0.0.0:8090" => service("PocketBase", "alpine:3", 8090,
            "/pb/pocketbase serve --http=0.0.0.0:8090").note("Mount /pb/pb_data for persistence. The image starts with an empty database."),
        "meilisearch --db-path ./meili_data" => service("Meilisearch", "getmeili/meilisearch:v1.15", 7700, "")
            .note("Provide MEILI_MASTER_KEY at runtime. Mount /meili_data to retain indexes."),
        "./bin/elasticsearch" => service("Elasticsearch", "docker.elastic.co/elasticsearch/elasticsearch:8.17.0", 9200, "")
            .note("Single node. Configure ELASTIC_PASSWORD at runtime and use HTTPS."),
        "ollama serve" => service("Ollama", "ollama/ollama:latest", 11434, "")
            .note("Mount /root/.ollama and download models separately."),
        "litellm --port 4000" => service("LiteLLM", "ghcr.io/berriai/litellm:v1.106.1", 4000, "--host 0.0.0.0 --port 4000")
            .note("Provide model configuration and provider credentials at runtime."),
        "minio server ./data --console-address :9001" =>
            service("MinIO", "quay.io/minio/minio:RELEASE.2025-09-06T17-38-46Z", 9001, "server /data --console-address :9001")
                .note("Set root credentials at runtime. Port 9001 is the console. Publish 9000 separately for S3."),
        "mailpit" => service("Mailpit", "axllent/mailpit:latest", 8025, "")
            .note("Port 8025 is the web UI. Publish 1025 separately for SMTP."),
        "rabbitmq-server" => service("RabbitMQ", "rabbitmq:4-management", 15672, "")
            .note("Set a user and password at runtime. Publish 5672 separately for AMQP."),
        "localstack start" => service("LocalStack", "localstack/localstack:latest", 4566, "")
            .note("Supply LOCALSTACK_AUTH_TOKEN at runtime. No host Docker socket is mounted."),
        "npx azurite --location ./azurite-data --silent" => service("Azurite", "mcr.microsoft.com/azure-storage/azurite", 10000,
            "azurite --blobHost 0.0.0.0 --queueHost 0.0.0.0 --tableHost 0.0.0.0 --location /data --silent")
            .note("Publish ports 10001 and 10002 separately for queues and tables."),
        "docker compose up" => stack("Docker Compose", "Open your Compose file to review, build and start the services separately."),
        "npx supabase start" => stack("Supabase", "Choose the self-hosted Supabase Compose file. The CLI config.toml alone cannot define a standalone image."),
        _ => return None,
    })
}

pub(super) fn setup(profile: Profile) -> String {
    let mut dockerfile = format!("FROM {}\n", profile.base);
    match profile.name {
        "Elasticsearch" => dockerfile.push_str("ENV discovery.type=single-node\n"),
        "PocketBase" => dockerfile.push_str(r#"ARG TARGETARCH
RUN apk add --no-cache ca-certificates unzip wget && \
    wget -qO /tmp/pb.zip "https://ganigeorgiev.com/meta/pocketbase/pocketbase/download/v0.43.1/pocketbase_0.43.1_linux_${TARGETARCH}.zip" && \
    unzip /tmp/pb.zip pocketbase -d /pb && rm /tmp/pb.zip
"#),
        _ => {}
    }
    dockerfile
}
