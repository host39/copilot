import { ProjectDetails } from "@web/routes/project/details";
import { useParams } from "react-router-dom";

/** `/projects/:projectId` shows a project (`/projects/new` is the New project dialog). */
export default function ProjectPage() {
  const { projectId = "" } = useParams();
  return <ProjectDetails key={projectId} id={projectId} />;
}
