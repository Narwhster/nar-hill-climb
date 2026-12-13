# Architecture

> Generated automatically from workspace source files by `cargo ready`. Do not edit by hand.
> Cargo supplies the workspace graph. Module arrows show imports and paths resolved by rust-analyzer in the default build, without procedural macro expansion. Red arrows mark cycles.

## Workspace crates

```mermaid
flowchart TD
    crate_nar_hill_climb["nar-hill-climb"]
    crate_nar_hill_climb_core["nar-hill-climb-core"]
    crate_nar_hill_climb_verification["nar-hill-climb-verification"]

    crate_nar_hill_climb --> crate_nar_hill_climb_core
    crate_nar_hill_climb_verification --> crate_nar_hill_climb
    crate_nar_hill_climb_verification --> crate_nar_hill_climb_core
```

## `nar-hill-climb-core` (`crates/core`)

```mermaid
flowchart TD
    m_config["config"]
    m_error["error"]
    m_id["id"]
    m_messages["messages"]
    m_nonempty["nonempty"]
    m_scale["scale"]
    m_tree["tree"]
    m_worker["worker"]
    subgraph sg_engine["engine"]
        m_engine__comparison["comparison"]
        m_engine__session["session"]
        m_engine__types["types"]
    end

    m_config --> m_error
    m_config --> m_id
    m_config --> m_nonempty
    m_engine__comparison --> m_config
    m_engine__comparison --> m_engine__types
    m_engine__comparison --> m_error
    m_engine__comparison --> m_id
    m_engine__comparison --> m_nonempty
    m_engine__comparison --> m_scale
    m_engine__comparison --> m_tree
    m_engine__session --> m_config
    m_engine__session --> m_engine__comparison
    m_engine__session --> m_engine__types
    m_engine__session --> m_error
    m_engine__session --> m_id
    m_engine__session --> m_nonempty
    m_engine__session --> m_scale
    m_engine__session --> m_tree
    m_engine__session --> m_worker
    m_engine__types --> m_config
    m_engine__types --> m_id
    m_engine__types --> m_scale
    m_engine__types --> m_tree
    m_engine__types --> m_worker
    m_error --> m_id
    m_messages --> m_engine__types
    m_tree --> m_error
    m_tree --> m_id
    m_worker --> m_config
    m_worker --> m_id
    m_worker --> m_nonempty
    m_worker --> m_scale
```

## `nar-hill-climb` (`crates/nar-hill-climb`)

```mermaid
flowchart TD
    m_nar_hill_climb["nar-hill-climb"]
    subgraph sg_lib["lib"]
        m_lib__diagnostics["diagnostics"]
        subgraph sg_lib__adapters["adapters"]
            m_lib__adapters__config["config"]
            m_lib__adapters__jj["jj"]
            m_lib__adapters__store["store"]
            subgraph sg_lib__adapters__t3["t3"]
                m_lib__adapters__t3__client["client"]
                m_lib__adapters__t3__oauth["oauth"]
            end
        end
        subgraph sg_lib__app["app"]
            m_lib__app__config_inspection["config_inspection"]
            m_lib__app__doctor["doctor"]
            m_lib__app__orchestrator["orchestrator"]
            m_lib__app__watchdog["watchdog"]
        end
        subgraph sg_lib__entrypoints["entrypoints"]
            m_lib__entrypoints__cli["cli"]
            m_lib__entrypoints__history["history"]
            m_lib__entrypoints__mcp["mcp"]
        end
        subgraph sg_lib__infra["infra"]
            m_lib__infra__fs["fs"]
            m_lib__infra__paths["paths"]
            m_lib__infra__time["time"]
        end
    end

    m_lib__adapters__config --> m_lib__adapters__jj
    m_lib__adapters__config --> m_lib__infra__paths
    m_lib__adapters__jj --> m_lib__diagnostics
    m_lib__adapters__store --> m_lib__diagnostics
    m_lib__adapters__store --> m_lib__infra__fs
    m_lib__adapters__store --> m_lib__infra__paths
    m_lib__adapters__t3__client --> m_lib__adapters__t3__oauth
    m_lib__adapters__t3__client --> m_lib__diagnostics
    m_lib__adapters__t3__client --> m_lib__infra__time
    m_lib__adapters__t3__oauth --> m_lib__diagnostics
    m_lib__adapters__t3__oauth --> m_lib__infra__fs
    m_lib__adapters__t3__oauth --> m_lib__infra__time
    m_lib__app__config_inspection --> m_lib__adapters__config
    m_lib__app__config_inspection --> m_lib__adapters__t3__oauth
    m_lib__app__config_inspection --> m_lib__infra__paths
    m_lib__app__doctor --> m_lib__adapters__config
    m_lib__app__doctor --> m_lib__adapters__jj
    m_lib__app__doctor --> m_lib__adapters__t3__client
    m_lib__app__doctor --> m_lib__adapters__t3__oauth
    m_lib__app__doctor --> m_lib__diagnostics
    m_lib__app__doctor --> m_lib__infra__paths
    m_lib__app__orchestrator --> m_lib__adapters__config
    m_lib__app__orchestrator --> m_lib__adapters__jj
    m_lib__app__orchestrator --> m_lib__adapters__store
    m_lib__app__orchestrator --> m_lib__adapters__t3__client
    m_lib__app__orchestrator --> m_lib__app__config_inspection
    m_lib__app__orchestrator --> m_lib__app__watchdog
    m_lib__app__orchestrator --> m_lib__diagnostics
    m_lib__app__orchestrator --> m_lib__infra__paths
    m_lib__app__orchestrator --> m_lib__infra__time
    m_lib__app__watchdog --> m_lib__adapters__store
    m_lib__app__watchdog --> m_lib__adapters__t3__client
    m_lib__app__watchdog --> m_lib__diagnostics
    m_lib__app__watchdog --> m_lib__infra__paths
    m_lib__app__watchdog --> m_lib__infra__time
    m_lib__entrypoints__cli --> m_lib__adapters__config
    m_lib__entrypoints__cli --> m_lib__adapters__store
    m_lib__entrypoints__cli --> m_lib__adapters__t3__oauth
    m_lib__entrypoints__cli --> m_lib__app__doctor
    m_lib__entrypoints__cli --> m_lib__app__orchestrator
    m_lib__entrypoints__cli --> m_lib__app__watchdog
    m_lib__entrypoints__cli --> m_lib__entrypoints__history
    m_lib__entrypoints__cli --> m_lib__entrypoints__mcp
    m_lib__entrypoints__cli --> m_lib__infra__paths
    m_lib__entrypoints__mcp --> m_lib__adapters__config
    m_lib__entrypoints__mcp --> m_lib__adapters__jj
    m_lib__entrypoints__mcp --> m_lib__adapters__store
    m_lib__entrypoints__mcp --> m_lib__adapters__t3__client
    m_lib__entrypoints__mcp --> m_lib__adapters__t3__oauth
    m_lib__entrypoints__mcp --> m_lib__app__config_inspection
    m_lib__entrypoints__mcp --> m_lib__app__orchestrator
    m_lib__entrypoints__mcp --> m_lib__entrypoints__history
    m_nar_hill_climb --> m_lib__entrypoints__cli
```

## `nar-hill-climb-verification` (`crates/verification`)

```mermaid
flowchart TD
    m_["root"]
    m_architecture["architecture"]
    m_checks["checks"]
    m_configuration["configuration"]
    m_document["document"]
    m_errors["errors"]
    m_main_helpers["main_helpers"]
    m_mcp["mcp"]
    m_messages["messages"]
    m_outputs["outputs"]
    m_prompts["prompts"]
    m_rust_graph["rust_graph"]
    m_sample["sample"]
    m_workspace["workspace"]

    m_ --> m_checks
    m_architecture --> m_rust_graph
    m_architecture --> m_workspace
    m_checks --> m_architecture
    m_checks --> m_configuration
    m_checks --> m_errors
    m_checks --> m_mcp
    m_checks --> m_messages
    m_checks --> m_outputs
    m_checks --> m_prompts
    m_checks --> m_sample
    m_checks --> m_workspace
    m_configuration --> m_document
    m_errors --> m_document
    m_errors --> m_main_helpers
    m_mcp --> m_document
    m_messages --> m_document
    m_outputs --> m_document
    m_outputs --> m_sample
    m_prompts --> m_document
    m_prompts --> m_main_helpers
    m_rust_graph --> m_workspace
    m_sample --> m_document
    m_sample --> m_main_helpers
```

